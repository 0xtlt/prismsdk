//! Only the installed native app can grant access by opening a database.
//! Never reuse a normal pool connection for a portable query.
use super::{Database, Digest, Mode, Output, Query, Reply, Sha256, Value};
use libsqlite3_sys as sqlite;
use sqlx::{
    AssertSqlSafe, Connection, Row, SqliteConnection, TypeInfo, ValueRef,
    sqlite::SqliteConnectOptions,
};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_SQL: usize = 64 * 1024;
const MAX_RESULT: usize = 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(2);

fn grant(dir: &Path, name: &str) -> PathBuf {
    let mut hash = Sha256::new();
    hash.update(
        option_env!("PRISM_OTA_CONFIG")
            .unwrap_or_default()
            .as_bytes(),
    );
    hash.update([0]);
    hash.update(name.as_bytes());
    dir.join(".prism-updates")
        .join("databases")
        .join(format!("{:x}", hash.finalize()))
}

pub(crate) fn authorize(dir: &Path, name: &str, migrations: &[&str]) {
    let path = grant(dir, name);
    let Ok(data) = serde_json::to_vec(&Database::new(name, migrations)) else {
        return;
    };
    // A read-only directory or an interrupted write just disables updates
    // using this database. Never fail an otherwise normal native open.
    if std::fs::read(&path).ok().as_ref() != Some(&data)
        && std::fs::create_dir_all(path.parent().unwrap()).is_ok()
    {
        let _ = std::fs::write(path, data);
    }
}

fn approved_path(dir: &Path, database: &Database) -> Option<PathBuf> {
    if !crate::is_file_name(&database.name) {
        return None;
    }
    let path = dir.join(&database.name);
    let expected = serde_json::to_vec(database).ok()?;
    (path.symlink_metadata().ok()?.is_file()
        && std::fs::read(grant(dir, &database.name)).ok()? == expected)
        .then_some(path)
}

/// Check a portable `Db::open` against databases opened by this release.
pub fn approved(dir: &Path, descriptor: &str) -> bool {
    serde_json::from_str(descriptor)
        .ok()
        .and_then(|database| approved_path(dir, &database))
        .is_some()
}

// The SQLite authorizer runs while compiling every statement, including
// statements in triggers. No attach, schema, transaction or pragma actions.
// The callback owns no state and never calls back into SQLite.
unsafe extern "C" fn allow_data(
    _: *mut c_void,
    action: c_int,
    _: *const c_char,
    second: *const c_char,
    _: *const c_char,
    _: *const c_char,
) -> c_int {
    match action {
        sqlite::SQLITE_SELECT
        | sqlite::SQLITE_READ
        | sqlite::SQLITE_UPDATE
        | sqlite::SQLITE_INSERT
        | sqlite::SQLITE_DELETE
        | sqlite::SQLITE_RECURSIVE => sqlite::SQLITE_OK,
        sqlite::SQLITE_FUNCTION if !second.is_null() => {
            // SAFETY: for SQLITE_FUNCTION the second argument is SQLite's
            // NUL-terminated function name, valid for this callback.
            let name = unsafe { CStr::from_ptr(second) }.to_bytes();
            let allowed = [
                "abs",
                "avg",
                "cast",
                "coalesce",
                "count",
                "date",
                "datetime",
                "glob",
                "group_concat",
                "hex",
                "ifnull",
                "instr",
                "julianday",
                "length",
                "like",
                "lower",
                "ltrim",
                "max",
                "min",
                "nullif",
                "replace",
                "round",
                "rtrim",
                "strftime",
                "substr",
                "sum",
                "time",
                "total",
                "trim",
                "typeof",
                "unixepoch",
                "upper",
            ];
            if allowed
                .iter()
                .any(|f| name.eq_ignore_ascii_case(f.as_bytes()))
            {
                sqlite::SQLITE_OK
            } else {
                sqlite::SQLITE_DENY
            }
        }
        _ => sqlite::SQLITE_DENY,
    }
}

async fn restrict(conn: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    let mut handle = conn.lock_handle().await?;
    let start = Instant::now();
    handle.set_progress_handler(1_000, move || start.elapsed() < TIME_LIMIT);
    let raw = handle.as_raw_handle().as_ptr();
    // SAFETY: the SQLx handle locks this live connection exclusively.
    // The static callback retains no pointers and needs no user data.
    unsafe {
        for (limit, value) in [
            (sqlite::SQLITE_LIMIT_LENGTH, MAX_RESULT as i32),
            (sqlite::SQLITE_LIMIT_SQL_LENGTH, MAX_SQL as i32),
            (sqlite::SQLITE_LIMIT_COLUMN, 128),
            (sqlite::SQLITE_LIMIT_VARIABLE_NUMBER, 128),
            (sqlite::SQLITE_LIMIT_ATTACHED, 0),
        ] {
            sqlite::sqlite3_limit(raw, limit, value);
        }
        if sqlite::sqlite3_set_authorizer(raw, Some(allow_data), std::ptr::null_mut())
            != sqlite::SQLITE_OK
        {
            return Err(sqlx::Error::Protocol("cannot restrict query".into()));
        }
    }
    Ok(())
}

async fn run(path: PathBuf, input: Query) -> Result<Output, sqlx::Error> {
    use futures_util::TryStreamExt;
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .busy_timeout(TIME_LIMIT)
        .row_buffer_size(1)
        .pragma("trusted_schema", "OFF");
    let mut conn = SqliteConnection::connect_with(&options).await?;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut conn)
        .await?;
    if version != input.database.migrations as i64 {
        return Err(sqlx::Error::Protocol("incompatible schema".into()));
    }
    restrict(&mut conn).await?;
    // The signed app supplies the query, as it does natively. Values are
    // bound separately. The connection enforces the operation allowlist.
    let mut query = sqlx::query(AssertSqlSafe(input.sql.as_str()));
    for param in input.params {
        query = match param {
            Value::Null => query.bind(Option::<i64>::None),
            Value::Bool(v) => query.bind(v),
            Value::String(v) => query.bind(v),
            Value::Number(v) if v.is_i64() => query.bind(v.as_i64()),
            Value::Number(v) if v.is_f64() => query.bind(v.as_f64()),
            Value::Array(_) => query.bind(
                serde_json::from_value::<Vec<u8>>(param)
                    .map_err(|_| sqlx::Error::Protocol("invalid blob".into()))?,
            ),
            _ => return Err(sqlx::Error::Protocol("unsupported parameter".into())),
        };
    }
    let mut output = Output::default();
    if matches!(input.mode, Mode::Execute) {
        let result = query.execute(&mut conn).await?;
        output.affected = result.rows_affected();
        output.inserted = result.last_insert_rowid();
    } else {
        let mut stream = query.fetch(&mut conn);
        let mut budget = MAX_RESULT;
        while let Some(row) = stream.try_next().await? {
            if output.rows.len() == 4096 {
                return Err(sqlx::Error::Protocol("too many rows".into()));
            }
            let mut cells = Vec::with_capacity(row.len());
            for i in 0..row.len() {
                let raw = row.try_get_raw(i)?;
                let value = match raw.type_info().name() {
                    _ if raw.is_null() => Value::Null,
                    "INTEGER" => Value::from(row.try_get_unchecked::<i64, _>(i)?),
                    "REAL" => Value::from(row.try_get_unchecked::<f64, _>(i)?),
                    "TEXT" => Value::from(row.try_get_unchecked::<String, _>(i)?),
                    "BLOB" => Value::from(row.try_get_unchecked::<Vec<u8>, _>(i)?),
                    _ => return Err(sqlx::Error::Protocol("unsupported result".into())),
                };
                let bytes =
                    serde_json::to_vec(&value).map_err(|e| sqlx::Error::Encode(e.into()))?;
                budget = budget
                    .checked_sub(bytes.len() + 1)
                    .ok_or_else(|| sqlx::Error::Protocol("result too large".into()))?;
                cells.push(value);
            }
            output.rows.push(cells);
            if matches!(input.mode, Mode::One) {
                break;
            }
        }
    }
    conn.close().await?;
    Ok(output)
}

/// Runs a bounded query from Prism's background worker. Keep native paths and
/// SQLite diagnostics on the device side of the protocol.
pub fn execute(dir: &Path, bytes: &[u8]) -> Result<Vec<u8>, serde_json::Error> {
    let input: Query = serde_json::from_slice(bytes)?;
    let result: Reply = match approved_path(dir, &input.database) {
        Some(path) if input.sql.len() <= MAX_SQL && input.params.len() <= 128 => crate::runtime()
            .block_on(run(path, input))
            .map_err(|_| "database query failed".to_owned()),
        _ => Err("database or query not authorized".into()),
    };
    serde_json::to_vec(&result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Db, temp_dir::TempDir};
    use serde_json::json;

    const MIGRATIONS: &[&str] =
        &["CREATE TABLE scores (id INTEGER PRIMARY KEY, label TEXT, score REAL)"];
    const NAME: &str = "history.db";

    fn invoke(dir: &Path, database: Database, sql: &str, params: Vec<Value>, mode: Mode) -> Reply {
        let request = Query {
            database,
            sql: sql.into(),
            params,
            mode,
        };
        let reply = execute(dir, &serde_json::to_vec(&request).unwrap()).unwrap();
        serde_json::from_slice(&reply).unwrap()
    }

    fn provision(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        let db = Db::connect_path(&dir.join(NAME), MIGRATIONS).unwrap();
        crate::runtime().block_on(db.pool.close());
    }

    #[test]
    fn data_round_trip_uses_the_installed_file() {
        let dir = TempDir::new("ota-data");
        provision(&dir);
        authorize(&dir, NAME, MIGRATIONS);
        let db = || Database::new(NAME, MIGRATIONS);
        assert!(approved(&dir, &serde_json::to_string(&db()).unwrap()));
        let written = invoke(
            &dir,
            db(),
            "INSERT INTO scores(label,score) VALUES (?,?)",
            vec![json!("Prism"), json!(1.5)],
            Mode::Execute,
        )
        .unwrap();
        assert_eq!((written.affected, written.inserted), (1, 1));
        let result = invoke(
            &dir,
            db(),
            "SELECT id, label, score, NULL, X'0aff' FROM scores WHERE id = ?",
            vec![json!(1)],
            Mode::All,
        )
        .unwrap();
        assert_eq!(
            json!(result.rows),
            json!([[1, "Prism", 1.5, null, [10, 255]]])
        );
        let result = invoke(
            &dir,
            db(),
            "SELECT COUNT(*), COALESCE(SUM(score), 0) FROM scores",
            vec![],
            Mode::One,
        )
        .unwrap();
        assert_eq!(json!(result.rows), json!([[1, 1.5]]));
    }

    #[test]
    fn only_a_native_open_can_approve_the_matching_name_and_schema() {
        let dir = TempDir::new("ota-grant");
        provision(&dir);
        let denied = |db| assert!(invoke(&dir, db, "SELECT 1", vec![], Mode::One).is_err());
        denied(Database::new(NAME, MIGRATIONS));
        authorize(&dir, NAME, MIGRATIONS);
        denied(Database::new("../history.db", MIGRATIONS));
        denied(Database::new("other.db", MIGRATIONS));
        denied(Database::new(NAME, &["SELECT 1"]));
        assert!(!dir.join("other.db").exists());
        authorize(&dir, NAME, &[]);
        denied(Database::new(NAME, &[]));
    }

    #[test]
    fn a_job_cannot_migrate_or_attach_another_database() {
        let dir = TempDir::new("ota-schema");
        provision(&dir);
        authorize(&dir, NAME, MIGRATIONS);
        for sql in [
            "CREATE TABLE another(a)",
            "DROP TABLE scores",
            "PRAGMA user_version=9",
            "ATTACH DATABASE ':memory:' AS other",
            "BEGIN",
            "VACUUM",
            "SELECT load_extension('ext')",
        ] {
            assert!(
                invoke(
                    &dir,
                    Database::new(NAME, MIGRATIONS),
                    sql,
                    vec![],
                    Mode::Execute
                )
                .is_err(),
                "{sql}"
            );
        }
        let result = invoke(
            &dir,
            Database::new(NAME, MIGRATIONS),
            "SELECT count(*) FROM scores",
            vec![],
            Mode::One,
        )
        .unwrap();
        assert_eq!(json!(result.rows), json!([[0]]));
    }
}
