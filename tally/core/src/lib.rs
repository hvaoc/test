//! Tally's data: no window, no GPUI. What the to-dos are ([`model`]), how
//! they are kept and merged between devices ([`record`], [`notes`]), and the
//! rules of every list ([`lists`], [`query`]).
//!
//! The storage and the merge rules are the ones Tally's Go engine has
//! (`things3-clone/desktop/core`): the same tables, the same operations on
//! the wire, so the sync server and the older apps read what this writes.

pub mod canon;
pub mod dates;
pub mod hlc;
pub mod library;
pub mod lists;
pub mod model;
#[cfg(not(target_family = "wasm"))]
pub mod net;
pub mod notes;
#[cfg(not(target_family = "wasm"))]
pub mod old;
pub mod ordering;
pub mod places;
pub mod query;
pub mod rank;
pub mod record;
pub mod sample;
pub mod sync;
pub mod words;

pub use library::Library;
pub use model::*;

/// Why something could not be read or kept.
#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    Json(serde_json::Error),
    /// A query asked for a field or an operator there is none of.
    Query(String),
    /// A notes document that could not be read.
    Notes(String),
    /// What the older app kept could not be brought.
    Old(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Sqlite(e) => write!(f, "the database: {e}"),
            Error::Json(e) => write!(f, "a stored value: {e}"),
            Error::Query(e) => write!(f, "the query: {e}"),
            Error::Notes(e) => write!(f, "the notes: {e}"),
            Error::Old(e) => write!(f, "the older app’s to-dos: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

/// 16 hex digits nobody else has.
pub(crate) fn random_hex() -> String {
    format!("{:016x}", random_u64())
}

pub(crate) fn random_u64() -> u64 {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    u64::from_le_bytes(bytes)
}
