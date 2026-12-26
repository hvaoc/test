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
    /// Someone's workspace to look at only.
    locked: bool,
}

/// Other to-dos altogether are shown now.
pub struct Replaced;
impl EventEmitter<Replaced> for Book {}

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

/// Open the to-dos: of the workspace this device is signed in to, or its
/// own.
pub fn open(cx: &mut App) {
    let account = crate::team::known();
    let (library, trouble) = match account.as_ref().map_or_else(own, crate::team::open) {
        Ok(library) => (library, None),
        Err(error) => trouble(&error),
    };
    // What would not open is not to be filled again from the server.
    let account = account.filter(|_| trouble.is_none());
    set(library, trouble, cx);
    crate::team::start(account, cx);
}

fn trouble(error: &anyhow::Error) -> (Library, Option<SharedString>) {
    log::error!("tally: the to-dos would not open: {error}");
    let library = Library::in_memory().expect("a database in memory");
    (library, Some(format!("Your to-dos would not open, so nothing you do now is saved. {error}").into()))
}

/// The to-dos kept at `file`, and whether there were none yet.
pub fn open_at(file: &std::path::Path) -> anyhow::Result<(Library, bool)> {
    #[cfg(target_family = "wasm")]
    return crate::web::open(file);
    #[cfg(not(target_family = "wasm"))]
    {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = !file.exists();
        Ok((Library::open(file)?, new))
    }
}

/// The to-dos that are only on this device, with the examples in them the
/// first time.
fn own() -> anyhow::Result<Library> {
    let folder = dotts_shell::app::config_dir().filter(|_| dotts_shell::app::info().persist);
    let mut library = match &folder {
        Some(folder) => {
            let (library, new) = open_at(&folder.join("tally.db"))?;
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

/// Show other to-dos in place of these.
pub fn replace(library: Library, cx: &mut App) {
    #[cfg(target_family = "wasm")]
    {
        crate::web::keep(cx);
        crate::web::shown();
    }
    publish(Some(library.shared()));
    book(cx).update(cx, |book, cx| {
        (book.library, book.trouble) = (library, None);
        cx.emit(Replaced);
        cx.notify();
    });
}

/// Show this device's own to-dos.
pub fn home(cx: &mut App) {
    let (library, trouble) = own().map_or_else(|error| trouble(&error), |library| (library, None));
    replace(library, cx);
    book(cx).update(cx, |book, _| book.trouble = trouble);
}

pub fn lock(locked: bool, cx: &mut App) {
    book(cx).update(cx, |book, cx| {
        if std::mem::replace(&mut book.locked, locked) != locked {
            cx.notify();
        }
    });
}

/// Keep what came from the server.
pub fn take_in(inbox: tally_core::sync::Inbox, cx: &mut App) -> Option<tally_core::sync::News> {
    book(cx).update(cx, |book, cx| {
        publish(None);
        let done = book.library.take_in(inbox);
        publish(Some(book.library.shared()));
        match done {
            Ok(news) => {
                if news.tasks || news.notes {
                    cx.notify();
                }
                Some(news)
            }
            Err(error) => {
                log::error!("tally: what came from the server was not kept: {error}");
                cx.emit(Failed(format!("What came from the server was not saved. {error}").into()));
                None
            }
        }
    })
}

fn set(library: Library, trouble: Option<SharedString>, cx: &mut App) {
    #[cfg(target_family = "wasm")]
    crate::web::shown();
    publish(Some(library.shared()));
    let book = cx.new(|_| Book { library, trouble, locked: false });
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
        if book.locked {
            cx.emit(Failed("You can look at this workspace but not change it.".into()));
            return None;
        }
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

/// [`change`] that adds a to-do, for the others in the workspace to be told.
pub fn add(cx: &mut App, f: impl FnOnce(&mut Library) -> tally_core::Result<String>) -> Option<String> {
    let id = change(cx, f)?;
    crate::team::team(cx).read(cx).say_added(&id);
    Some(id)
}

/// Whether these to-dos can only be looked at.
pub fn locked(cx: &App) -> bool {
    book(cx).read(cx).locked
}

/// The to-dos as the bytes of a file, where they are kept by hand.
#[cfg(target_family = "wasm")]
pub fn image(cx: &mut App) -> tally_core::Result<Vec<u8>> {
    book(cx).update(cx, |book, _| book.library.store.image())
}
