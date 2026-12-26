//! Tally in a browser: where its to-dos are kept, how it reaches the server,
//! and how it starts. `web/tally.js` is the other half.
//!
//! SQLite runs on a copy in memory. What changes in it is put into the
//! browser's own store, in pieces, within a second and when the page goes
//! out of sight. One tab at a time has the to-dos (`web/index.html`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt as _;
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::*;
use js_sys::{Array, Function, Uint8Array};
use serde_json::Value;
use tally_core::Library;
use tally_core::sync::{Answer, Call, Heard, Wire};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[wasm_bindgen(module = "/web/tally.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn load() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn save(name: &str, size: f64, numbers: Array, pieces: Array) -> Result<JsValue, JsValue>;
    fn leaving(keep: &Function);
    async fn pause(ms: f64);
    #[wasm_bindgen(catch)]
    async fn call(url: &str, token: Option<String>, body: Option<String>) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn line(url: &str, heard: &Function) -> Result<JsValue, JsValue>;
    fn say(line: &JsValue, text: &str);
    fn hang_up(line: &JsValue);
    pub fn ready();
    fn address() -> String;
    fn plain_address();
    fn icons_came(then: &Function);
}

fn why(error: JsValue) -> String {
    error.dyn_ref::<js_sys::Error>().map_or_else(|| format!("{error:?}"), |error| String::from(error.message()))
}

// ---- the to-dos

const PIECE: usize = 65536;

#[derive(Default)]
struct Kept {
    /// Each database as it was last put into the browser's store, by name.
    images: HashMap<String, Vec<u8>>,
    /// Those to be put there whole, for something went wrong.
    whole: HashSet<String>,
    /// The one last opened, to be shown next. None when it would not open:
    /// what is shown instead is not to take its place.
    opened: Option<String>,
    /// The one shown, and how much had been written when it was last kept.
    shown: Option<(String, u64)>,
    saving: usize,
    waiting: Vec<Function>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
    static HANDLE: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

/// The to-dos kept as `file`, and whether there were none yet.
pub fn open(file: &Path) -> anyhow::Result<(Library, bool)> {
    let name = file.file_name().and_then(|name| name.to_str()).unwrap_or("tally.db").to_string();
    KEPT.with_borrow_mut(|kept| {
        kept.opened = None;
        let image = kept.images.get(&name);
        let library = match image {
            Some(image) => Library::from_image(image)?,
            None => Library::in_memory()?,
        };
        let new = image.is_none();
        kept.opened = Some(name);
        Ok((library, new))
    })
}

/// The to-dos last opened are the ones shown, and kept, from now on.
pub fn shown() {
    KEPT.with_borrow_mut(|kept| kept.shown = kept.opened.take().map(|name| (name, u64::MAX)));
}

/// Put what changed into the browser's store. Its writes are done in the
/// order they are asked for.
pub fn keep(cx: &mut App) {
    let writes = crate::book::library(cx).store.writes();
    let Some(name) = KEPT.with_borrow(|kept| kept.shown.as_ref().filter(|(_, last)| *last != writes).map(|(name, _)| name.clone())) else {
        return done();
    };
    let image = match crate::book::image(cx) {
        Ok(image) => image,
        Err(error) => {
            log::error!("tally: the to-dos can't be read to be kept: {error}");
            return done();
        }
    };
    let (size, numbers, pieces) = (image.len(), Array::new(), Array::new());
    KEPT.with_borrow_mut(|kept| {
        let was = if kept.whole.remove(&name) { None } else { kept.images.get(&name) }.map(Vec::as_slice).unwrap_or_default();
        for (n, piece) in image.chunks(PIECE).enumerate() {
            if was.chunks(PIECE).nth(n) != Some(piece) {
                numbers.push(&JsValue::from(n as f64));
                pieces.push(&Uint8Array::from(piece));
            }
        }
        kept.images.insert(name.clone(), image);
        kept.shown = Some((name.clone(), writes));
        kept.saving += 1;
    });
    spawn_local(async move {
        let saved = save(&name, size as f64, numbers, pieces).await;
        KEPT.with_borrow_mut(|kept| {
            kept.saving -= 1;
            if let Err(error) = saved {
                log::error!("tally: the to-dos were not kept: {}", why(error));
                // All of them, at the next look.
                if let Some((_, last)) = kept.shown.as_mut().filter(|(shown, _)| *shown == name) {
                    *last = u64::MAX;
                }
                kept.whole.insert(name);
            }
        });
        done();
    });
}

/// Tell whoever waited for the to-dos to be kept.
fn done() {
    let waiting = KEPT.with_borrow_mut(|kept| if kept.saving > 0 { Vec::new() } else { std::mem::take(&mut kept.waiting) });
    waiting.iter().for_each(|then| _ = then.call0(&JsValue::NULL));
}

/// Look every second whether there is something new to keep.
fn keep_on(cx: &mut App) {
    let (ask, mut asked) = mpsc::unbounded::<Function>();
    let hears = Closure::<dyn FnMut(Function)>::new(move |then| _ = ask.unbounded_send(then));
    leaving(hears.as_ref().unchecked_ref());
    hears.forget();
    cx.spawn(async move |cx| {
        while let Some(then) = asked.next().await {
            KEPT.with_borrow_mut(|kept| kept.waiting.push(then));
            cx.update(keep);
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        loop {
            pause(1000.).await;
            cx.update(keep);
        }
    })
    .detach();
}

// ---- the server

#[derive(Clone, Default)]
pub struct Http;

impl Wire for Http {
    /// Asked on the page's own thread, which is all that may; the answer can
    /// be waited for anywhere.
    fn send(&self, asked: Call) -> impl Future<Output = Result<Answer, String>> {
        let (tell, told) = oneshot::channel();
        spawn_local(async move {
            let body = asked.body.map(|body| body.to_string());
            let answer = call(&asked.url, asked.token.map(|token| token.to_string()), body).await.map_err(why).map(|answer| {
                let answer = Array::from(&answer);
                let text = answer.get(1).as_string().unwrap_or_default();
                Answer { status: answer.get(0).as_f64().unwrap_or_default() as u16, body: serde_json::from_str(&text).unwrap_or(Value::Null) }
            });
            _ = tell.send(answer);
        });
        async move { told.await.unwrap_or_else(|_| Err("The page is closing.".into())) }
    }
}

/// Hear what the server says at `url`, and tell it what comes in `say`: as
/// on a computer (`tally_core::net::listen`). Dropped, the line is closed.
pub fn listen(url: String, words: mpsc::UnboundedReceiver<Value>, heard: impl Fn(Heard) + Send + 'static) -> impl Future<Output = ()> + Send {
    let (hold, dropped) = oneshot::channel::<()>();
    spawn_local(async move {
        futures_util::future::select(Box::pin(stay(url, words, heard)), dropped).await;
    });
    async move {
        let _hold = hold;
        std::future::pending::<()>().await
    }
}

/// Closes with whoever has it.
struct Line(JsValue, #[expect(dead_code)] Closure<dyn FnMut(String, String)>);

impl Drop for Line {
    fn drop(&mut self) {
        hang_up(&self.0);
    }
}

async fn stay(url: String, mut words: mpsc::UnboundedReceiver<Value>, heard: impl Fn(Heard)) {
    enum Next {
        Heard(String, String),
        Say(Option<Value>),
    }
    let mut here: Option<Value> = None;
    let mut wait = 1000.;
    loop {
        let (tell, mut told) = mpsc::unbounded();
        let hears = Closure::<dyn FnMut(String, String)>::new(move |what, text| _ = tell.unbounded_send((what, text)));
        if let Ok(socket) = line(&url, hears.as_ref().unchecked_ref()) {
            let line = Line(socket, hears);
            loop {
                let next = match futures_util::future::select(told.next(), words.next()).await {
                    futures_util::future::Either::Left((said, _)) => said.map_or(Next::Heard("lost".into(), String::new()), |(what, text)| Next::Heard(what, text)),
                    futures_util::future::Either::Right((word, _)) => Next::Say(word),
                };
                match next {
                    Next::Heard(what, _) if what == "open" => {
                        wait = 1000.;
                        heard(Heard::Open);
                        if let Some(here) = &here {
                            say(&line.0, &here.to_string());
                        }
                    }
                    Next::Heard(what, text) if what == "said" => {
                        if let Some(said) = Heard::read(&text) {
                            heard(said);
                        }
                    }
                    Next::Heard(..) => break,
                    Next::Say(None) => return,
                    Next::Say(Some(word)) => {
                        say(&line.0, &word.to_string());
                        if word["type"] == "presence" {
                            here = Some(word);
                        }
                    }
                }
            }
            heard(Heard::Lost);
        }
        pause(wait).await;
        wait = f64::min(wait * 2., 60_000.);
    }
}

// ---- starting

/// A browser lends a page none of the computer's fonts: the app's own, and
/// one with only the signs of keys (⌘ ⌥ ↵), which that lacks.
pub fn add_fonts(cx: &App) {
    let fonts: [&'static [u8]; 5] = [
        include_bytes!("../web/fonts/IBMPlexSans-Regular.ttf"),
        include_bytes!("../web/fonts/IBMPlexSans-Italic.ttf"),
        include_bytes!("../web/fonts/IBMPlexSans-Bold.ttf"),
        include_bytes!("../web/fonts/IBMPlexSans-BoldItalic.ttf"),
        include_bytes!("../web/fonts/TallyKeys-Regular.ttf"),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts.map(std::borrow::Cow::Borrowed).to_vec()) {
        log::error!("tally: the fonts would not load: {error}");
    }
}

/// The link from an email the page was opened with, once: loading the page
/// again does not follow it again.
pub fn link() -> Option<String> {
    let link = Some(address()).filter(|link| crate::links::known(link))?;
    plain_address();
    Some(link)
}

/// The kit's icons are fetched when they are first drawn, and are there only
/// for the next drawing.
fn draw_icons_that_came(cx: &mut App) {
    let (tell, mut told) = mpsc::unbounded::<()>();
    let came = Closure::<dyn FnMut()>::new(move || _ = tell.unbounded_send(()));
    icons_came(came.as_ref().unchecked_ref());
    came.forget();
    cx.spawn(async move |cx| {
        while told.next().await.is_some() {
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

#[wasm_bindgen(start)]
pub async fn start() -> Result<(), JsValue> {
    gpui_kit::platform::web_init();
    let found = load().await?;
    let found = Array::from(&found);
    let images = found.iter().filter_map(|pair| {
        let pair = Array::from(&pair);
        Some((pair.get(0).as_string()?, Uint8Array::new(&pair.get(1)).to_vec()))
    });
    KEPT.with_borrow_mut(|kept| kept.images = images.collect());
    // What the fonts lack is drawn by the browser: emoji, and Chinese,
    // Japanese and Korean.
    let platform = Rc::new(WebPlatform::new_with_backend_and_font_fallback(false, WebBackendPreference::Auto, CanvasFontFallback::EmojiAndCjk));
    let http = std::sync::Arc::new(platform.fetch_http_client());
    let handle = Application::with_platform(platform).with_http_client(http).with_assets(dotts_shell::assets::Assets).run_embedded(|cx| {
        crate::boot(cx);
        keep_on(cx);
        draw_icons_that_came(cx);
        crate::open_window(cx);
    });
    // Dropped, it would close the app.
    HANDLE.with_borrow_mut(|slot| *slot = Some(handle));
    Ok(())
}
