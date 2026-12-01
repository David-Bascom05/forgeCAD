//! The Postgres store on WASI: not there (no driver builds for it). `--db` is refused with
//! [`UNAVAILABLE`]; the file store and file accounts work as everywhere.

use std::sync::Arc;

pub const UNAVAILABLE: &str = "postgres: not available in this build (WASI)";

/// Never made on WASI.
#[derive(Debug)]
pub struct Pg {
    _never: std::convert::Infallible,
}

pub fn connect(_url: &str) -> Result<Arc<Pg>, String> {
    Err(UNAVAILABLE.into())
}

pub fn accounts(_url: &str) -> Result<crate::accounts::Accounts, String> {
    Err(UNAVAILABLE.into())
}

pub fn share_db(pg: Arc<Pg>) -> Box<dyn crate::sharing::ShareDb> {
    match pg._never {}
}
