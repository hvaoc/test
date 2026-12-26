//! The to-dos as the windows share them. Everything on screen reads
//! [`library`] and changes it only through [`change`].

use std::sync::{Arc, RwLock};

use gpui_kit::*;
use tally_core::Library;
use tally_core::dates::Now;
use tally_core::model::State;

pub struct Book {
    library: Library,
    /// Why nothing is being kept, when it is not.
    pub trouble: Option<SharedString>,
}

/// A change that could not be kept.
pub struct Failed(pub SharedString);
impl EventEmitter<Failed> for Book {}

struct Handle(Entity<Book>);
impl Global for Handle {}

/// The state for what has no `App` to read it from: a tab's name, and the
/// search, which runs off the window's thread.
static SHOWN: RwLock<Option<Arc<State>>> = RwLock::new(None);

pub fn shown() -> Option<Arc<State>> {
    SHOWN.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn publish(state: Option<Arc<State>>) {
    *SHOWN.write().unwrap_or_else(|e| e.into_inner()) = state;
}

/// Open the database, with the examples in it the first time.
pub fn open(cx: &mut App) {
    let (library, trouble) = match opened() {
        Ok(library) => (library, None),
        Err(error) => {
            log::error!("tally: the to-dos would not open: {error}");
            let library = Library::in_memory().expect("a database in memory");
            (library, Some(format!("Your to-dos would not open, so nothing you do now is saved. {error}").into()))
        }
    };
    set(library, trouble, cx);
}

fn opened() -> anyhow::Result<Library> {
    let folder = dotts_shell::app::config_dir().filter(|_| dotts_shell::app::info().persist);
    let mut library = match &folder {
        Some(folder) => {
            std::fs::create_dir_all(folder)?;
            let file = folder.join("tally.db");
            let new = !file.exists();
            let library = Library::open(&file)?;
            if !new {
                return Ok(library);
            }
            library
        }
        None => Library::in_memory()?,
    };
    library.add_samples(&Now::local().today)?;
    Ok(library)
}

fn set(library: Library, trouble: Option<SharedString>, cx: &mut App) {
    publish(Some(library.shared()));
    let book = cx.new(|_| Book { library, trouble });
    cx.set_global(Handle(book));
}

pub fn book(cx: &App) -> Entity<Book> {
    cx.global::<Handle>().0.clone()
}

pub fn library(cx: &App) -> &Library {
    &cx.global::<Handle>().0.read(cx).library
}

/// Change the to-dos and draw again. A failure is said in the window, and
/// what is shown stays what is kept.
pub fn change<T>(cx: &mut App, f: impl FnOnce(&mut Library) -> tally_core::Result<T>) -> Option<T> {
    book(cx).update(cx, |book, cx| {
        // Let go of, so that the change need not copy everything first.
        publish(None);
        let done = f(&mut book.library);
        publish(Some(book.library.shared()));
        cx.notify();
        done.inspect_err(|error| {
            log::error!("tally: a change was not kept: {error}");
            cx.emit(Failed(format!("That was not saved. {error}").into()));
        })
        .ok()
    })
}
