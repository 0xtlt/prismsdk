//! The query, bind and fetch operations supported on the portable target.
//! The application job runs on a worker. Each await receives its result
//! from that worker's native SQLite connection.
use super::{Database, Mode, Output, Query, Reply, Value};
use crate::{App, Db};
use std::future::Future;
use std::task::{Context, Poll, Waker};

thread_local! {
    static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn opened() -> Vec<String> {
    OPENED.take()
}

#[derive(Clone, Debug)]
pub struct SqlitePool(Database);

impl Db {
    pub fn open(_: &App, name: &str, migrations: &[&str]) -> Result<Self, sqlx::Error> {
        if !crate::is_file_name(name) {
            return Err(sqlx::Error("invalid database name".into()));
        }
        let database = Database::new(name, migrations);
        OPENED.with_borrow_mut(|names| names.push(serde_json::to_string(&database).unwrap()));
        Ok(Self {
            pool: SqlitePool(database),
        })
    }
}

pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("a portable database job can only await database operations"),
    }
}

pub mod sqlx {
    pub use super::SqlitePool;
    use super::*;
    use serde::{Serialize, de::DeserializeOwned};
    use std::marker::PhantomData;

    #[derive(Debug)]
    pub struct Error(pub(super) String);
    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }
    impl std::error::Error for Error {}

    pub struct QueryAs<T> {
        sql: &'static str,
        params: Result<Vec<Value>, Error>,
        scalar: bool,
        output: PhantomData<T>,
    }

    pub struct SqliteQueryResult(Output);

    impl SqliteQueryResult {
        pub fn rows_affected(&self) -> u64 {
            self.0.affected
        }
        pub fn last_insert_rowid(&self) -> i64 {
            self.0.inserted
        }
    }

    pub fn query(sql: &'static str) -> QueryAs<Vec<Value>> {
        query_as(sql)
    }

    pub fn query_as<T>(sql: &'static str) -> QueryAs<T> {
        QueryAs {
            sql,
            params: Ok(vec![]),
            scalar: false,
            output: PhantomData,
        }
    }

    pub fn query_scalar<T>(sql: &'static str) -> QueryAs<T> {
        QueryAs {
            scalar: true,
            ..query_as(sql)
        }
    }

    impl<T: DeserializeOwned> QueryAs<T> {
        pub fn bind(mut self, value: impl Serialize) -> Self {
            self.params = self.params.and_then(|mut args| {
                args.push(serde_json::to_value(value).map_err(|e| Error(e.to_string()))?);
                Ok(args)
            });
            self
        }

        fn run(self, pool: &SqlitePool, mode: Mode) -> Result<Output, Error> {
            let query = Query {
                database: pool.0.clone(),
                sql: self.sql.into(),
                params: self.params?,
                mode,
            };
            let reply: Reply = prism_core::update::worker_call(2, &query)
                .ok_or_else(|| Error("database service unavailable".into()))?;
            reply.map_err(Error)
        }

        fn fetch(self, pool: &SqlitePool, mode: Mode) -> Result<Vec<T>, Error> {
            let scalar = self.scalar;
            self.run(pool, mode)?
                .rows
                .into_iter()
                .map(|row| {
                    let value = if scalar {
                        row.into_iter().next().unwrap_or_default()
                    } else {
                        Value::Array(row)
                    };
                    serde_json::from_value(value).map_err(|e| Error(e.to_string()))
                })
                .collect()
        }

        pub async fn fetch_one(self, pool: &SqlitePool) -> Result<T, Error> {
            self.fetch_optional(pool)
                .await?
                .ok_or_else(|| Error("row not found".into()))
        }

        pub async fn fetch_optional(self, pool: &SqlitePool) -> Result<Option<T>, Error> {
            Ok(self.fetch(pool, Mode::One)?.pop())
        }

        pub async fn fetch_all(self, pool: &SqlitePool) -> Result<Vec<T>, Error> {
            self.fetch(pool, Mode::All)
        }

        pub async fn execute(self, pool: &SqlitePool) -> Result<SqliteQueryResult, Error> {
            self.run(pool, Mode::Execute).map(SqliteQueryResult)
        }
    }
}
