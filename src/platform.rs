//! What the desktop and the browser do differently, kept in one place. The rest of the app asks
//! here for the time, for background work, for files and the data folder, and for file dialogs, so
//! it reads the same on both. On the desktop each of these is what Caprice always did; in the
//! browser, where `std` compiles but panics or fails when run, each has its own way. The `std`
//! calls that panic there are disallowed everywhere else (`clippy.toml`).

#![allow(clippy::disallowed_methods)]

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui;

pub mod compiler;
pub mod fs;
pub mod program;
#[cfg(target_arch = "wasm32")]
mod worker;

#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Background work running in the browser's workers, and whether any has news since the last frame.
#[cfg(target_arch = "wasm32")]
static RUNNING: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_arch = "wasm32")]
static WOKEN: AtomicBool = AtomicBool::new(false);

/// Do `work` in the background: on a thread on the desktop, in a Web Worker in the browser. The
/// work gets owned data and gives its answer on a channel; in the browser it must share no lock with
/// the main thread, for a page's main thread that waits on one is stopped dead (Chromium).
pub fn spawn(work: impl FnOnce() + Send + 'static) {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(work);
    #[cfg(target_arch = "wasm32")]
    {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        let started = worker::spawn(Box::new(move || {
            work();
            RUNNING.fetch_sub(1, Ordering::SeqCst);
            WOKEN.store(true, Ordering::SeqCst);
        }));
        if let Err(e) = started {
            RUNNING.fetch_sub(1, Ordering::SeqCst);
            web_sys::console::error_1(&e);
        }
    }
}

/// How background work asks for a frame when it has something to show. On the desktop it asks egui;
/// in the browser egui's `Context` cannot go to a worker at all, so the work leaves word here and
/// the main thread asks for the frame (`keep_awake`).
#[derive(Clone)]
pub struct Waker(#[cfg(not(target_arch = "wasm32"))] egui::Context);

impl Waker {
    pub fn new(ctx: &egui::Context) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        return Waker(ctx.clone());
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            Waker()
        }
    }

    pub fn wake(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.0.request_repaint();
        #[cfg(target_arch = "wasm32")]
        WOKEN.store(true, Ordering::SeqCst);
    }
}

/// Called each frame. In the browser: a frame at once if background work has news, and every
/// 50 ms while any is still running, so what it sends is never left waiting.
pub fn keep_awake(ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    let _ = ctx;
    #[cfg(target_arch = "wasm32")]
    if WOKEN.swap(false, Ordering::SeqCst) {
        ctx.request_repaint();
    } else if RUNNING.load(Ordering::SeqCst) > 0 {
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

/// The app's data folder, where its versions and settings are kept, as each system has it. In the
/// browser it is a folder among the browser's own files (`fs`).
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_arch = "wasm32")]
    return Some(PathBuf::from("/caprice"));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if cfg!(target_os = "macos") {
            return home.map(|h| h.join("Library/Application Support/Caprice Web"));
        }
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        data.or_else(|| home.map(|h| h.join(".local/share"))).map(|d| d.join("caprice-web"))
    }
}

/// The time now, since 1970. In the browser the system clock of `std` panics; the page's clock is
/// `Date.now()`, in milliseconds.
pub fn since_epoch() -> Duration {
    #[cfg(not(target_arch = "wasm32"))]
    return std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    #[cfg(target_arch = "wasm32")]
    return Duration::from_secs_f64(js_sys::Date::now() / 1000.0);
}

/// Seconds east of UTC where the writer is, if it can be found: on the desktop from `date`, in
/// the browser from the page's clock.
pub fn utc_offset() -> Option<i64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let out = std::process::Command::new("date").arg("+%z").output().ok()?;
        crate::words::utc_offset(String::from_utf8_lossy(&out.stdout).trim())
    }
    #[cfg(target_arch = "wasm32")]
    return Some(-(js_sys::Date::new_0().get_timezone_offset() as i64) * 60);
}

/// A number for this run of the app, to tell it from another one started at the same moment. A
/// page has no process id (asking `std` for one panics), so it draws one at random.
pub fn run_id() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    return std::process::id() as u64;
    #[cfg(target_arch = "wasm32")]
    return (js_sys::Math::random() * u32::MAX as f64) as u64;
}

/// Can Claude be asked? Not yet in the browser, which needs a server of its own for it
/// (WEB_PLAN step 6): until then the Claude and Scene menus are off there (`App::claude`).
pub const CLAUDE: bool = cfg!(not(target_arch = "wasm32"));

/// Is the page hidden (another tab shown, the window minimised, or the tab closing)? Never on the
/// desktop, where closing has its own question.
pub fn page_hidden() -> bool {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window().and_then(|w| w.document()).is_some_and(|d| d.hidden());
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// The shorter side of the screen, in points, whichever way it is held: in the browser the
/// device's screen (`screen`), never the window, which a phone's keyboard shortens and which turns
/// with it; on the desktop the monitor's, when the system tells it. A phone's is under
/// `view::NARROW` held either way (`ui::held`).
pub fn screen_short_side(ctx: &egui::Context) -> Option<f32> {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window().and_then(|w| w.screen().ok()).and_then(|s| {
        let (w, h) = (s.width().ok()?, s.height().ok()?);
        Some(w.min(h) as f32 / ctx.zoom_factor())
    });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.input(|i| i.viewport().monitor_size).map(|s| s.min_elem())
}

/// In the browser: a frame as soon as the page is hidden or shown, so the app sees it at once
/// (`App::page_hidden`) rather than at its next frame, which may come too late for a tab closing.
#[cfg(target_arch = "wasm32")]
pub fn frame_on_visibility_change(ctx: &egui::Context) {
    use wasm_bindgen::JsCast;
    let ctx = ctx.clone();
    let wake = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || ctx.request_repaint());
    if let Some(document) = web_sys::window().and_then(|w| w.document()) {
        let _ = document.add_event_listener_with_callback("visibilitychange", wake.as_ref().unchecked_ref());
    }
    // It listens as long as the page is there.
    wake.forget();
}

thread_local! {
    /// Tests lose the page's drawing here, and see the page loaded again.
    #[cfg(not(target_arch = "wasm32"))]
    static LOST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    #[cfg(not(target_arch = "wasm32"))]
    static RELOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Has the page lost what it draws with, the GPU's WebGL context or WebGPU device? A phone's
/// browser takes it from a page in the background, and eframe cannot draw again (`again.rs`).
/// Never on the desktop.
pub fn drawing_lost() -> bool {
    #[cfg(target_arch = "wasm32")]
    return browser::drawing_lost();
    #[cfg(not(target_arch = "wasm32"))]
    LOST.with(|l| l.get())
}

/// Tests lose the page's drawing, as a phone's browser does.
#[cfg(test)]
pub fn lose_drawing(lost: bool) {
    LOST.with(|l| l.set(lost));
    RELOADED.with(|r| r.set(false));
}

/// In the browser: load the page again, without asking before leaving, once the files written
/// so far are kept (IndexedDB writes after the app has written to `fs`).
pub fn reload() {
    #[cfg(target_arch = "wasm32")]
    {
        browser::warn_on_leaving(false);
        // Back at once with the same device id (`again.rs`): its pen is not given away meanwhile.
        browser::live_back_soon();
        wasm_bindgen_futures::spawn_local(async {
            let _ = wasm_bindgen_futures::JsFuture::from(fs::settled()).await;
            if let Some(window) = web_sys::window() {
                let _ = window.location().reload();
            }
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    RELOADED.with(|r| r.set(true));
}

/// Tests: was the page loaded again?
#[cfg(test)]
pub fn reloaded() -> bool {
    RELOADED.with(|r| r.get())
}

thread_local! {
    static BY_FINGER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the pointer was last pressed by a finger rather than a mouse or a pen. The frame cannot
/// always tell by its touches: in the browser eframe tells a press before the touch that made it,
/// and runs a frame on that press alone (and presses again, where the first finger is, for every
/// other finger). Never on the desktop, where egui has no touches but a touch screen's.
pub fn pressed_by_finger() -> bool {
    BY_FINGER.with(|f| f.get())
}

/// What `pressed_by_finger` says from now on: the browser's own press tells it; tests say it.
#[cfg_attr(not(any(test, target_arch = "wasm32")), allow(dead_code))]
pub fn set_pressed_by_finger(by: bool) {
    BY_FINGER.with(|f| f.set(by));
}

/// In the browser: note what each press was made with (`pressed_by_finger`), before eframe hears of it.
#[cfg(target_arch = "wasm32")]
pub fn note_what_presses() {
    use wasm_bindgen::JsCast;
    let note = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::PointerEvent)>::new(|e: web_sys::PointerEvent| {
        set_pressed_by_finger(e.pointer_type() == "touch");
    });
    // On the window and capturing: before the canvas's own listeners.
    if let Some(window) = web_sys::window() {
        let _ = window.add_event_listener_with_callback_and_bool("pointerdown", note.as_ref().unchecked_ref(), true);
    }
    note.forget();
}

/// In the browser: whether leaving the page now would lose changes, so that the browser asks
/// first ("Leave site?"). It cannot ask Caprice's own question: the page is going.
pub fn warn_on_leaving(on: bool) {
    #[cfg(target_arch = "wasm32")]
    browser::warn_on_leaving(on);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = on;
}

thread_local! {
    /// The page's history has an entry for the story shown (`story_shown`), on top.
    static ENTRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests press the browser's back button here.
    #[cfg(not(target_arch = "wasm32"))]
    static BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// In the browser: whether a story is shown, rather than the welcome page. While one is, the
/// page's history has an entry for it, so that the browser's back button (a phone's) comes to
/// Caprice (`went_back`) rather than leaving the page. Closing the story from the File menu leaves
/// the entry there: taken away later (`history.back()`), its going back would arrive late and
/// could close the next story.
pub fn story_shown(shown: bool) {
    if shown && !ENTRY.with(|e| e.replace(true)) {
        #[cfg(target_arch = "wasm32")]
        browser::story_entry();
    }
}

/// Was the browser's back button pressed since last asked? Its entry is gone then.
pub fn went_back() -> bool {
    #[cfg(target_arch = "wasm32")]
    let back = browser::took_back();
    #[cfg(not(target_arch = "wasm32"))]
    let back = BACK.with(|b| b.replace(false));
    if back {
        ENTRY.with(|e| e.set(false));
    }
    back
}

/// Tests press the browser's back button.
#[cfg(test)]
pub fn press_back() {
    BACK.with(|b| b.set(true));
}

/// In the browser: a frame as soon as the back button is pressed.
#[cfg(target_arch = "wasm32")]
pub fn frame_on_back(ctx: &egui::Context) {
    use wasm_bindgen::JsCast;
    let ctx = ctx.clone();
    let wake = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || ctx.request_repaint()).into_js_value();
    browser::on_back(wake.unchecked_ref());
}

thread_local! {
    /// Tests put formatted text (HTML) and text on the clipboard here.
    #[cfg(test)]
    static CLIPBOARD: std::cell::RefCell<(Option<String>, Option<String>)> = const { std::cell::RefCell::new((None, None)) };
}

/// The formatted text (HTML) that came on the clipboard with the plain `text` just pasted, from
/// Word, LibreOffice, Google Docs or a web page; taken, so a later paste never finds it. egui
/// passes on only the plain text. In the browser the page heard the paste first and kept both;
/// on the desktop the clipboard still holds them.
pub fn pasted_html(text: &str) -> Option<String> {
    #[cfg(test)]
    let html = {
        let _ = text;
        CLIPBOARD.with(|c| c.borrow_mut().0.take())
    };
    #[cfg(all(target_arch = "wasm32", not(test)))]
    let html = browser::pasted_html(text);
    #[cfg(not(any(test, target_arch = "wasm32")))]
    let html = {
        let _ = text;
        arboard::Clipboard::new().ok().and_then(|mut c| c.get().html().ok())
    };
    html.filter(|h| !h.trim().is_empty())
}

/// Tests copy formatted text from another program: the next paste brings `html` with it.
#[cfg(test)]
pub fn put_html_on_clipboard(html: &str) {
    CLIPBOARD.with(|c| c.borrow_mut().0 = Some(html.to_owned()));
}

/// Tests copy text in another program, for Insert › Paste as Markdown to read.
#[cfg(test)]
pub fn put_text_on_clipboard(text: &str) {
    CLIPBOARD.with(|c| c.borrow_mut().1 = Some(text.to_owned()));
}

/// The text on the clipboard, read when the writer asks (Paste as Markdown), sent on `tx`: none if
/// it cannot be read. In the browser the page may first ask the writer whether Caprice may see it,
/// so it comes later; on the desktop, at once.
pub fn read_clipboard(tx: std::sync::mpsc::Sender<Option<String>>, wake: Waker) {
    #[cfg(test)]
    let _ = tx.send(CLIPBOARD.with(|c| c.borrow().1.clone()));
    #[cfg(all(target_arch = "wasm32", not(test)))]
    wasm_bindgen_futures::spawn_local(async move {
        let text = wasm_bindgen_futures::JsFuture::from(browser::read_clipboard()).await.ok().and_then(|t| t.as_string());
        let _ = tx.send(text);
        wake.wake();
    });
    #[cfg(not(any(test, target_arch = "wasm32")))]
    let _ = tx.send(arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok()));
    #[cfg(not(all(target_arch = "wasm32", not(test))))]
    wake.wake();
}

/// A file dialog to show: the kinds of file it offers, and the name it suggests.
#[derive(Clone, Default)]
pub struct Dialog {
    pub filters: Vec<(String, Vec<String>)>,
    pub name: Option<String>,
}

impl Dialog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_filter(mut self, name: &str, extensions: &[&str]) -> Self {
        self.filters.push((name.to_owned(), extensions.iter().map(|e| (*e).to_owned()).collect()));
        self
    }

    pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Show the system's dialog, to choose a file to read (`pick`) or where to write one; it waits
    /// for the writer, so it runs off the frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn show(self, pick: bool) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new();
        for (name, extensions) in &self.filters {
            d = d.add_filter(name, extensions);
        }
        if let Some(name) = &self.name {
            d = d.set_file_name(name);
        }
        if pick { d.pick_file() } else { d.save_file() }
    }

    /// What the browser's file picker takes: the extensions offered, as `.png,.jpg`.
    #[cfg(target_arch = "wasm32")]
    fn accept(&self) -> String {
        self.filters.iter().flat_map(|(_, exts)| exts.iter().map(|e| format!(".{e}"))).collect::<Vec<_>>().join(",")
    }
}

/// Where a file written to be given to the writer goes in the browser: written there, it is
/// downloaded rather than kept (`fs`).
#[cfg(target_arch = "wasm32")]
pub const DOWNLOADS: &str = "/downloads";
/// Where a file the writer gives the browser is put to be read: kept in memory only.
#[cfg(target_arch = "wasm32")]
pub const UPLOADS: &str = "/uploads";

/// In the browser: let the writer pick a file from their computer, put it in the folder `into`
/// among the browser's files (under a name of its own there) and send its path on `tx`; `None`
/// if they cancel. The picker is the page's, so this stays on the main thread.
#[cfg(target_arch = "wasm32")]
pub fn upload(dialog: &Dialog, into: PathBuf, tx: std::sync::mpsc::Sender<Option<PathBuf>>, wake: Waker) {
    let accept = dialog.accept();
    wasm_bindgen_futures::spawn_local(async move {
        let picked = browser::pick_file(&accept).await;
        let path = picked.and_then(|(name, bytes)| {
            let path = free_name(&into, &name);
            fs::write(&path, bytes).ok().map(|()| path)
        });
        let _ = tx.send(path);
        wake.wake();
    });
}

/// `name` in `dir`, or, if a file has it already, `name 2`, `name 3`…
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn free_name(dir: &std::path::Path, name: &str) -> PathBuf {
    let path = std::path::Path::new(name);
    let stem = path.file_stem().map_or(name.into(), |s| s.to_string_lossy());
    let ext = path.extension().map(|e| e.to_string_lossy());
    (1..)
        .map(|k| {
            let stem = if k == 1 { stem.to_string() } else { format!("{stem} {k}") };
            dir.join(ext.as_ref().map_or(stem.clone(), |e| format!("{stem}.{e}")))
        })
        .find(|p| !fs::exists(p))
        .unwrap_or_else(|| dir.join(name))
}

/// A request to Caprice's own server (`web/api`, R33): the path there, the method, its headers
/// and what it sends.
pub struct Request {
    pub method: &'static str,
    pub path: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Option<Vec<u8>>,
}

/// The server's answer: its status (0 when none came: offline, or the server is not there), the
/// headers Caprice reads, and what it sent.
#[derive(Default, Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// The headers of an answer that Caprice reads (the page can see only those it names).
#[cfg(target_arch = "wasm32")]
const READ: [&str; 4] = ["ETag", "X-Caprice-Name", "Retry-After", "X-Caprice-Scenes-Left"];

/// In the browser: send `request` to the page's own server, and its answer to `tx`. It is the
/// page's `fetch`, waited for on the main thread, so it shares nothing with the workers.
#[cfg(target_arch = "wasm32")]
pub fn send(request: Request, tx: std::sync::mpsc::Sender<Answer>, wake: Waker) {
    send_hearing(request, tx, None, wake);
}

/// As `send`, for an answer that takes minutes and says it is still coming (a round of making a
/// theme, R36): `heard` is told of each piece of it as it comes.
#[cfg(target_arch = "wasm32")]
pub fn send_long(request: Request, tx: std::sync::mpsc::Sender<Answer>, heard: std::sync::mpsc::Sender<()>, wake: Waker) {
    send_hearing(request, tx, Some(heard), wake);
}

#[cfg(target_arch = "wasm32")]
fn send_hearing(request: Request, tx: std::sync::mpsc::Sender<Answer>, heard: Option<std::sync::mpsc::Sender<()>>, wake: Waker) {
    use wasm_bindgen::JsCast;
    let names = js_sys::Array::new();
    let values = js_sys::Array::new();
    for (name, value) in &request.headers {
        names.push(&(*name).into());
        values.push(&value.into());
    }
    let reads: js_sys::Array = READ.iter().map(|h| wasm_bindgen::JsValue::from(*h)).collect();
    // Kept until the answer is in, for the page calls it until then.
    let hearing = heard.map(|heard| {
        let wake = wake.clone();
        wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
            let _ = heard.send(());
            wake.wake();
        })
    });
    let function = hearing.as_ref().map(|h| h.as_ref().unchecked_ref::<js_sys::Function>().clone());
    // The body is copied out of the app's memory before `send` returns: it is shared, and the
    // request cannot hold it as it is.
    let sending = browser::send(request.method, &request.path, names, values, request.body.as_deref(), reads, function);
    wasm_bindgen_futures::spawn_local(async move {
        let answer = sending.await;
        drop(hearing);
        let _ = tx.send(answer);
        wake.wake();
    });
}

/// Whether this device has a network at all, as the browser knows it (`navigator.onLine`): when it
/// says no, there is none; when it says yes, the server may still be out of reach.
#[cfg(target_arch = "wasm32")]
pub fn online() -> bool {
    browser::online()
}

/// What a connection to a story's room heard (R34): it opened, a message, or it closed, with the
/// code it closed with.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Open,
    Message(String),
    Closed(u16),
}

/// A connection to a story's room on Caprice's server (`web/api/room.js`, R34), open until it is
/// dropped: the page's WebSocket in the browser, a stand-in in tests. What it heard is taken each
/// frame; it wakes the app when there is some.
pub trait LiveSocket {
    fn send(&self, text: &str);
    fn take(&self) -> Vec<Heard>;
}

/// In the browser: a WebSocket to `path` on the page's own server. It sends "ping" now and then,
/// answered by the room without waking it, so the connection stays open and costs nothing.
#[cfg(target_arch = "wasm32")]
pub fn live(path: &str, wake: Waker) -> Box<dyn LiveSocket> {
    use wasm_bindgen::JsCast;
    let wake = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || wake.wake()).into_js_value();
    Box::new(browser::PageSocket(browser::live_open(path, wake.unchecked_ref())))
}

/// This browser and its system, as another device names it: "Firefox on Linux".
#[cfg(target_arch = "wasm32")]
pub fn device_name() -> String {
    browser::device_name()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn device_name() -> String {
    format!("Caprice on {}", std::env::consts::OS)
}

/// In the browser: leave the page for `path` on its own server (signing in, which comes back).
/// Only once IndexedDB has every file written before, as with `reload`: the story was saved, and
/// `cloud.json` told that a sign-in was begun, just before.
#[cfg(target_arch = "wasm32")]
pub fn go_to(path: &str) {
    let path = path.to_owned();
    wasm_bindgen_futures::spawn_local(async move {
        let _ = wasm_bindgen_futures::JsFuture::from(fs::settled()).await;
        if let Some(window) = web_sys::window() {
            let _ = window.location().assign(&path);
        }
    });
}

/// In the browser: whether the server left its note that this browser is signed in, a cookie the
/// page can read (`web/api/worker.js`). It outlasts `cloud.json` where IndexedDB does not last:
/// Ladybird forgets it on the way back from Google, and whenever it is closed.
#[cfg(target_arch = "wasm32")]
pub fn signed_in_here() -> bool {
    browser::signed_in_here()
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    // What the page does for files: its picker, downloads, a PDF in a tab, and fetching its own.
    // Bytes going out are copied out of the app's memory first, which is shared with the workers
    // and so cannot go into a Blob as it is.
    // The page's own ways first, where Caprice wants another: the browser asks before leaving
    // with changes not kept, and Caprice's shortcuts (`editor.rs`, `App::frame`) are not the
    // browser's (Ctrl+R aligns right rather than reloading the page, Ctrl+F finds in the story).
    // Copy, cut and paste stay the browser's: egui takes them from its events. Only in the page,
    // not in a worker, which imports this too.
    #[wasm_bindgen(inline_js = r#"
        let warn = false;
        export function warn_on_leaving(on) { warn = on; }
        // The GPU taken from the page (`drawing_lost`): its WebGL context, told on the canvas, or its
        // WebGPU device, told only to whoever asked for it, so the asking is watched from here on.
        // This runs before the app starts, and so before eframe asks.
        let lost = false;
        export function drawing_lost() { return lost; }
        if (typeof document !== "undefined") {
            addEventListener("webglcontextlost", () => { lost = true; }, true);
            if (typeof GPUAdapter !== "undefined") {
                const ask = GPUAdapter.prototype.requestDevice;
                GPUAdapter.prototype.requestDevice = async function (...args) {
                    const device = await ask.apply(this, args);
                    device.lost.then((info) => { if (info.reason !== "destroyed") lost = true; });
                    return device;
                };
            }
        }
        // While a story is shown the page's history has an entry for it: back (a phone's too)
        // takes it away, and Caprice hears of it rather than the page going.
        let went_back = false;
        export function story_entry() { history.pushState({ caprice: "story" }, ""); }
        export function took_back() { const was = went_back; went_back = false; return was; }
        export function on_back(wake) { addEventListener("popstate", () => { went_back = true; wake(); }); }
        if (typeof document !== "undefined") {
            addEventListener("beforeunload", e => { if (warn) { e.preventDefault(); e.returnValue = ""; } });
            const ours = new Set(["z", "y", "enter", "l", "e", "j", "b", "i", "u", "a", "f", "h", "n", "p", "=", "+", "-", "0"]);
            addEventListener("keydown", e => {
                if (!(e.ctrlKey || e.metaKey)) return;
                const key = e.key.toLowerCase();
                // Ctrl+Shift+R still reloads; Caprice has no use for it. Ctrl+Alt+1/2 set headings.
                if (ours.has(key) || (key === "r" && !e.shiftKey) || (e.altKey && (key === "1" || key === "2"))) e.preventDefault();
            }, { capture: true });
        }
        // What a paste brings besides its plain text (`pasted_html`): the formatted text of Word,
        // LibreOffice, Google Docs and web pages. Heard on the window, capturing, so before eframe,
        // which takes only the plain text; kept with that text, to be sure it is the same paste.
        let pasted = null;
        if (typeof document !== "undefined") {
            addEventListener("paste", e => {
                const data = e.clipboardData;
                pasted = data ? { text: data.getData("text").replace(/\r\n/g, "\n"), html: data.getData("text/html") } : null;
            }, { capture: true });
        }
        export function pasted_html(text) {
            const was = pasted;
            pasted = null;
            return was && was.html && was.text === text ? was.html : undefined;
        }
        // The clipboard's text, for Paste as Markdown; the browser may ask the writer first.
        export function read_clipboard() {
            if (!navigator.clipboard || !navigator.clipboard.readText) return Promise.resolve(undefined);
            return navigator.clipboard.readText().catch(() => undefined);
        }
        export function pick_file(accept) {
            return new Promise(done => {
                const input = document.createElement("input");
                input.type = "file";
                input.accept = accept;
                input.addEventListener("change", async () => {
                    const f = input.files && input.files[0];
                    done(f ? [f.name, new Uint8Array(await f.arrayBuffer())] : null);
                });
                input.addEventListener("cancel", () => done(null));
                input.click();
            });
        }
        // A request to the page's own server: the header that says it is Caprice asking (no
        // other site can add it), and its answer, or status 0 when none came.
        // With `heard`, the answer is read as it comes, and `heard` is called for each piece: a
        // round of making a theme says every few seconds that it is still at work.
        export function api_send(method, path, names, values, body, reads, heard) {
            const headers = new Headers({ "X-Caprice": "1" });
            names.forEach((n, i) => headers.set(n, values[i]));
            const sent = fetch(path, {
                method, headers, body: body ? new Uint8Array(body) : undefined,
                credentials: "same-origin", cache: "no-store", redirect: "manual",
            });
            return (async () => {
                try {
                    const r = await sent;
                    let got;
                    if (heard && r.body) {
                        const pieces = [];
                        const reading = r.body.getReader();
                        for (let p = await reading.read(); !p.done; p = await reading.read()) {
                            pieces.push(p.value);
                            heard();
                        }
                        got = new Uint8Array(pieces.reduce((n, p) => n + p.length, 0));
                        pieces.reduce((at, p) => (got.set(p, at), at + p.length), 0);
                    } else {
                        got = new Uint8Array(await r.arrayBuffer());
                    }
                    return [r.status, reads.map(h => r.headers.get(h) ?? ""), got];
                } catch {
                    return [0, reads.map(() => ""), new Uint8Array()];
                }
            })();
        }
        export function online() { return navigator.onLine; }
        // The server's note that this browser is signed in (`signed_in_here`).
        export function signed_in_here() {
            return document.cookie.split(";").some(c => c.trim().startsWith("__Host-caprice-in="));
        }
        // A file from where the page came from. A request that has gone quiet for ten seconds,
        // before its answer or within it, is given up and asked again, three times in all; one that
        // is slow but moving is waited for. On a connection that had stalled (a hall's Wi-Fi) a font
        // never came, and the garden of every theme waited for it (R21).
        export async function fetch_bytes(url, quiet = 10000, tries = 3) {
            for (let t = 1; ; t++) {
                const stop = new AbortController();
                let timer;
                const moving = () => {
                    clearTimeout(timer);
                    timer = setTimeout(() => stop.abort(new Error(`${url}: nothing came for ${quiet / 1000} s`)), quiet);
                };
                try {
                    moving();
                    const r = await fetch(url, { signal: stop.signal });
                    // The server's answer that there is no such file is not asked again.
                    if (r.status >= 400 && r.status < 500) throw Object.assign(new Error(`${url}: ${r.status}`), { final: true });
                    if (!r.ok) throw new Error(`${url}: ${r.status}`);
                    const reader = r.body.getReader();
                    const parts = [];
                    for (let got = await reader.read(); !got.done; got = await reader.read()) {
                        parts.push(got.value);
                        moving();
                    }
                    const bytes = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
                    parts.reduce((at, p) => (bytes.set(p, at), at + p.length), 0);
                    return bytes;
                } catch (e) {
                    const why = stop.signal.aborted ? stop.signal.reason : e;
                    if (t >= tries || e.final) throw why;
                    console.warn(`Caprice asks again for ${url} (${why.message ?? why})`);
                    await new Promise(done => setTimeout(done, 1000 * t));
                } finally {
                    clearTimeout(timer);
                }
            }
        }
        // Each of `urls`, asked for all at once: its bytes, or why it did not come.
        export function fetch_each(urls) {
            return Promise.all(urls.map(url => fetch_bytes(url).catch(e => String(e?.message ?? e))));
        }
        // The folder the fonts are in, named for their contents (web/build.sh), as the page says.
        export function fonts_dir() {
            return document.querySelector('meta[name="caprice-fonts"]')?.content ?? "fonts/";
        }
        export function show_pdf(bytes) {
            const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "application/pdf" }));
            window.open(url, "_blank");
            setTimeout(() => URL.revokeObjectURL(url), 600000);
        }
        // A story's room (R34): its WebSocket, what it heard since last taken, and a ping now and
        // then, which the room answers without waking.
        const sockets = new Map();
        let next_socket = 1;
        // The page going (its tab closed, another page opened in it), each room hears that this
        // device left, and frees its pen at once: a tab opened next would otherwise follow the one
        // closed for half a minute. Loaded again to come straight back (`live_back_soon`), it keeps it.
        let leaving = 1000;
        addEventListener("pagehide", () => {
            for (const s of sockets.values()) {
                clearInterval(s.ping);
                if (s.ws.readyState <= 1) s.ws.close(leaving, "Left");
            }
        });
        export function live_back_soon() {
            leaving = 4003;
        }
        export function live_open(path, wake) {
            const id = next_socket++;
            const s = { ws: new WebSocket((location.protocol === "https:" ? "wss://" : "ws://") + location.host + path), heard: [] };
            const hear = h => { s.heard.push(h); wake(); };
            s.ws.onopen = () => hear(["open"]);
            s.ws.onmessage = e => { if (typeof e.data === "string" && e.data !== "pong") hear(["message", e.data]); };
            s.ws.onclose = e => { clearInterval(s.ping); hear(["closed", e.code]); };
            s.ping = setInterval(() => { if (s.ws.readyState === 1) s.ws.send("ping"); }, 25000);
            sockets.set(id, s);
            return id;
        }
        export function live_send(id, text) {
            const s = sockets.get(id);
            if (s && s.ws.readyState === 1) s.ws.send(text);
        }
        export function live_take(id) {
            const s = sockets.get(id);
            if (!s) return [];
            const heard = s.heard;
            s.heard = [];
            return heard;
        }
        export function live_close(id) {
            const s = sockets.get(id);
            if (!s) return;
            clearInterval(s.ping);
            s.ws.onclose = null;
            s.ws.close(1000, "Left");
            sockets.delete(id);
        }
        export function device_name() {
            const ua = navigator.userAgent;
            const browser = /Edg\//.test(ua) ? "Edge" : /Firefox\//.test(ua) ? "Firefox" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "a browser";
            const system = /Android/.test(ua) ? "Android" : /iPhone|iPad|iPod/.test(ua) ? "iOS" : /Mac OS X/.test(ua) ? "macOS"
                : /Windows/.test(ua) ? "Windows" : /CrOS/.test(ua) ? "ChromeOS" : /Linux/.test(ua) ? "Linux" : "another system";
            return `${browser} on ${system}`;
        }
        export function download(name, bytes) {
            const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)]));
            const a = document.createElement("a");
            a.href = url;
            a.download = name;
            document.body.appendChild(a);
            a.click();
            a.remove();
            setTimeout(() => URL.revokeObjectURL(url), 30000);
        }
    "#)]
    extern "C" {
        #[wasm_bindgen(js_name = pick_file)]
        async fn js_pick_file(accept: &str) -> JsValue;
        #[wasm_bindgen(js_name = download)]
        fn js_download(name: &str, bytes: &[u8]);
        pub fn warn_on_leaving(on: bool);
        pub fn drawing_lost() -> bool;
        pub fn story_entry();
        pub fn took_back() -> bool;
        pub fn on_back(wake: &js_sys::Function);
        pub fn pasted_html(text: &str) -> Option<String>;
        pub fn read_clipboard() -> js_sys::Promise;
        #[wasm_bindgen(js_name = show_pdf)]
        fn js_show_pdf(bytes: &[u8]);
        #[wasm_bindgen(js_name = fetch_each)]
        async fn js_fetch_each(urls: js_sys::Array) -> JsValue;
        #[wasm_bindgen(js_name = fonts_dir)]
        fn js_fonts_dir() -> String;
        pub fn live_open(path: &str, wake: &js_sys::Function) -> u32;
        fn live_send(id: u32, text: &str);
        fn live_take(id: u32) -> js_sys::Array;
        fn live_close(id: u32);
        pub fn live_back_soon();
        pub fn device_name() -> String;
        #[wasm_bindgen(js_name = api_send)]
        fn js_api_send(
            method: &str, path: &str, names: js_sys::Array, values: js_sys::Array, body: Option<Box<[u8]>>, reads: js_sys::Array,
            heard: Option<js_sys::Function>,
        ) -> js_sys::Promise;
        pub fn online() -> bool;
        pub fn signed_in_here() -> bool;
    }

    /// Send a request to the page's own server (`platform::send`); the request is made before this
    /// returns, and the answer is waited for after.
    pub fn send(
        method: &str, path: &str, names: js_sys::Array, values: js_sys::Array, body: Option<&[u8]>, reads: js_sys::Array,
        heard: Option<js_sys::Function>,
    ) -> impl std::future::Future<Output = super::Answer> + use<> {
        let read: Vec<String> = reads.iter().filter_map(|h| h.as_string()).collect();
        let promise = js_api_send(method, path, names, values, body.map(Box::from), reads, heard);
        async move {
            let Ok(got) = wasm_bindgen_futures::JsFuture::from(promise).await else { return super::Answer::default() };
            let got = js_sys::Array::from(&got);
            let values = js_sys::Array::from(&got.get(1));
            let headers = read.into_iter().zip(values.iter()).filter_map(|(n, v)| Some((n, v.as_string()?))).filter(|(_, v)| !v.is_empty());
            super::Answer {
                status: got.get(0).as_f64().unwrap_or(0.0) as u16,
                headers: headers.collect(),
                body: js_sys::Uint8Array::new(&got.get(2)).to_vec(),
            }
        }
    }

    /// A story's room's WebSocket, by the page's number for it; closed when dropped.
    pub struct PageSocket(pub u32);

    impl super::LiveSocket for PageSocket {
        fn send(&self, text: &str) {
            live_send(self.0, text);
        }

        fn take(&self) -> Vec<super::Heard> {
            live_take(self.0)
                .iter()
                .filter_map(|h| {
                    let h = js_sys::Array::from(&h);
                    match h.get(0).as_string()?.as_str() {
                        "open" => Some(super::Heard::Open),
                        "message" => Some(super::Heard::Message(h.get(1).as_string()?)),
                        _ => Some(super::Heard::Closed(h.get(1).as_f64().unwrap_or(0.0) as u16)),
                    }
                })
                .collect()
        }
    }

    impl Drop for PageSocket {
        fn drop(&mut self) {
            live_close(self.0);
        }
    }

    /// The files at `urls`, from where the page came from, asked for all at once: each one's
    /// bytes, or why it did not come. A request gone quiet is asked again (`fetch_bytes`).
    pub async fn fetch_each(urls: &[String]) -> Vec<Result<Vec<u8>, String>> {
        let got = js_sys::Array::from(&js_fetch_each(urls.iter().map(|u| JsValue::from_str(u)).collect()).await);
        got.iter().map(|g| g.dyn_into::<js_sys::Uint8Array>().map(|b| b.to_vec()).map_err(|e| e.as_string().unwrap_or_default())).collect()
    }

    /// The font file `name`: in a folder named for the fonts' contents, kept for good (`web/build.sh`).
    pub fn font_url(name: &str) -> String {
        format!("{}{name}", js_fonts_dir())
    }

    /// The file the writer picks: its name and bytes.
    pub async fn pick_file(accept: &str) -> Option<(String, Vec<u8>)> {
        let picked = js_pick_file(accept).await;
        if picked.is_null() || picked.is_undefined() {
            return None;
        }
        let picked = js_sys::Array::from(&picked);
        Some((picked.get(0).as_string()?, js_sys::Uint8Array::new(&picked.get(1)).to_vec()))
    }

    pub fn download(name: &str, bytes: &[u8]) {
        js_download(name, bytes);
    }

    /// A PDF in a new tab, where the browser shows it and can print it.
    pub fn show_pdf(bytes: &[u8]) {
        js_show_pdf(bytes);
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use browser::{download, fetch_each, font_url, show_pdf};
