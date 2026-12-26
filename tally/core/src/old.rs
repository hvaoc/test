//! Bringing in what the older app for the desktop kept: `records.db`, the
//! to-dos, and `store.ydoc.json`, their notes and the settings. Its folder
//! is only read. The database is opened as a copy, since opening one can
//! write to it, and the older app may be running.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::record::Store;
use crate::{Error, Library, Result, Status, notes};

const RECORDS: &str = "records.db";
const DOCS: &str = "store.ydoc.json";

/// What there was to bring.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brought {
    pub tasks: usize,
    pub projects: usize,
    pub notes: usize,
    /// The older app's settings, by its names for them.
    pub settings: Map<String, Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Docs {
    scopes: std::collections::BTreeMap<String, String>,
    /// All in one document, as it was at first.
    snapshot: String,
}

/// Whether `folder` is one the older app kept to-dos in.
pub fn is_there(folder: &Path) -> bool {
    folder.join(RECORDS).is_file()
}

fn broken(what: impl std::fmt::Display) -> Error {
    Error::Old(what.to_string())
}

/// A copy to open, gone again afterwards.
struct Copy(PathBuf);

impl Drop for Copy {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

impl Copy {
    fn of(folder: &Path) -> Result<Self> {
        let copy = Copy(std::env::temp_dir().join(format!("tally-import-{}", crate::random_hex())));
        let mut private = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
        private.create(&copy.0).map_err(broken)?;
        // The database and what is not in it yet belong together: again,
        // when the older app wrote between the two.
        let parts = [RECORDS.to_string(), format!("{RECORDS}-wal")];
        let stamp = || parts.clone().map(|part| fs::metadata(folder.join(part)).ok().map(|m| (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH))));
        for _ in 0..5 {
            let before = stamp();
            for (part, there) in parts.iter().zip(&before) {
                let to = copy.0.join(part);
                if there.is_some() {
                    fs::copy(folder.join(part), to).map_err(broken)?;
                } else {
                    _ = fs::remove_file(to);
                }
            }
            if stamp() == before {
                return Ok(copy);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Err(broken("the older app is writing to it. Quit it and try again"))
    }
}

/// What the older app kept in `folder`, as a library of its own.
fn read(folder: &Path) -> Result<Library> {
    if !is_there(folder) {
        return Err(broken("there are no to-dos of the older app in that folder"));
    }
    let docs: Docs = match fs::read(folder.join(DOCS)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| broken("its notes could not be read"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Docs::default(),
        Err(error) => return Err(broken(error)),
    };
    if docs.scopes.is_empty() && !docs.snapshot.is_empty() {
        return Err(broken("it was last used by an early version. Open the older app once and try again"));
    }
    let copy = Copy::of(folder)?;
    let mut old = Library::in_memory()?;
    {
        let records = Store::open(&copy.0.join(RECORDS))?;
        old.store.bring(&records)?;
    }
    for (scope, state) in &docs.scopes {
        if scope == notes::SETTINGS || scope.starts_with("note:") {
            let state = STANDARD.decode(state).map_err(|_| broken("its notes could not be read"))?;
            old.store.doc_merge(scope, &state)?;
        }
    }
    old.reload()?;
    Ok(old)
}

impl Library {
    /// Put what the older app kept in `folder` here too. What was changed
    /// later, there or here, stays as it is; so doing it twice is no harm.
    pub fn bring_old(&mut self, folder: &Path) -> Result<Brought> {
        let old = read(folder)?;
        self.bring(&old)?;
        let state = old.state();
        Ok(Brought {
            tasks: state.tasks.iter().filter(|t| t.status != Status::Trashed).count(),
            projects: state.projects.len(),
            notes: old.store.noted()?.len(),
            settings: old.store.shared_settings()?,
        })
    }
}
