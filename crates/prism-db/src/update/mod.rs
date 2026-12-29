//! Prism's portable query boundary. Only the installed application opens
//! databases, authorizes their migration lists and runs SQLite.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[cfg(target_os = "wasi")]
pub mod guest;
#[cfg(not(target_os = "wasi"))]
mod host;
#[cfg(not(target_os = "wasi"))]
pub(crate) use host::authorize;
#[cfg(not(target_os = "wasi"))]
pub use host::{approved, execute};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Database {
    name: String,
    migrations: usize,
    schema: [u8; 32],
}

impl Database {
    fn new(name: &str, migrations: &[&str]) -> Self {
        let mut digest = Sha256::new();
        for sql in migrations {
            digest.update((sql.len() as u64).to_le_bytes());
            digest.update(sql.as_bytes());
        }
        Self {
            name: name.into(),
            migrations: migrations.len(),
            schema: digest.finalize().into(),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Mode {
    Execute,
    One,
    All,
}

#[derive(Serialize, Deserialize)]
struct Query {
    database: Database,
    sql: String,
    params: Vec<Value>,
    mode: Mode,
}

#[derive(Default, Serialize, Deserialize)]
struct Output {
    rows: Vec<Vec<Value>>,
    affected: u64,
    inserted: i64,
}

type Reply = Result<Output, String>;
