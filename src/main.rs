mod again;
mod backdrop;
mod bands;
mod bundle;
mod book;
mod cast;
mod claude;
mod cloud;
mod contents;
mod dropcap;
mod edit;
mod editor;
mod eggs;
mod emblem;
mod export;
mod fileio;
mod fonts;
mod gallery;
mod ideas;
mod images;
mod layout;
mod making;
mod leave;
mod live;
mod model;
mod motion;
mod notes;
mod numbers;
mod own;
mod paginate;
mod paste;
mod peek;
mod platform;
mod print;
mod render;
mod review;
mod scratchpad;
mod search;
mod shelf;
mod sketch;
mod start;
mod textbox;
mod theme;
mod ui;
mod versions;
mod view;
mod words;

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{self, Key, Modifiers, Pos2, Rect};

use fonts::FontBook;
use model::{Doc, Style};
use search::Search;
use theme::apply_theme;

/// The app icon, for window managers that take it from the window (the launcher uses the installed files).
#[cfg(not(target_arch = "wasm32"))]
fn window_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/icon-256.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}

/// The app as it starts, on the desktop and in the browser alike.
fn start_app(cc: &eframe::CreationContext) -> App {
    apply_theme(&cc.egui_ctx);
    // We handle zoom ourselves so the docks keep their size.
    cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
    App::new(&cc.egui_ctx)
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 900.0])
            // Narrower, the docks have no room for their first tools (`ui::MIN_WINDOW`).
            .with_min_inner_size(ui::MIN_WINDOW)
            .with_title("Caprice")
            .with_app_id("Caprice")
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Caprice",
        options,
        Box::new(|cc| {
            let mut app = start_app(cc);
            // `caprice some.caprice` opens that document (once the first frame has fonts to lay it out).
            app.startup_file = std::env::args_os().nth(1).map(Into::into);
            // Without one, it welcomes the writer and asks what to write in (`start.rs`).
            app.start.open = app.startup_file.is_none();
            Ok(Box::new(app))
        }),
    )
}

/// In the browser the app reads its files, then draws on the page's canvas, and always begins with
/// the welcome.
#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;
    let canvas = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("caprice"))
        .and_then(|c| c.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .expect("the page has a canvas with the id caprice");
    wasm_bindgen_futures::spawn_local(async {
        // The browser's files first (versions, theme, stories), so the app never waits for one.
        if let Err(e) = platform::fs::load().await {
            web_sys::console::error_1(&format!("Caprice could not read its files: {e}").into());
        }
        let started = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    let mut app = start_app(cc);
                    app.start.open = true;
                    // Loaded again for a drawing lost (`again.rs`): back to the story, not the welcome.
                    app.again.look();
                    platform::frame_on_visibility_change(&cc.egui_ctx);
                    platform::frame_on_back(&cc.egui_ctx);
                    platform::note_what_presses();
                    Ok(Box::new(app))
                }),
            )
            .await;
        if let Err(e) = started {
            web_sys::console::error_1(&e);
            // Said on the page too, as the loading text says it (a phone has no console to look in).
            let doc = web_sys::window().and_then(|w| w.document());
            if let (Some(doc), Some(body)) = (&doc, doc.as_ref().and_then(|d| d.body()))
                && let Ok(note) = doc.create_element("div")
            {
                note.set_id("loading");
                note.set_class_name("failed");
                note.set_text_content(Some(&format!("Caprice could not open. {}", e.as_string().unwrap_or_else(|| format!("{e:?}")))));
                let _ = body.append_child(&note);
            }
        }
    });
}

/// How the pages look and move as you go through them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Appearance {
    /// Pages turn over like a book's, hinged on their left edge.
    Book,
    /// Pages slide off to the left and tuck in under the pile behind.
    Paperstack,
}

pub struct App {
    pub doc: Doc,
    pub appearance: Appearance,
    /// Caret and the other end of the selection, as positions in the flow (chars).
    pub caret: usize,
    pub anchor: usize,
    /// Horizontal position kept while moving up and down through lines.
    pub want_x: Option<f32>,
    /// At a soft line wrap, does the caret sit at the start of the next row (rather than the end of this one)?
    pub prefer_next: bool,
    pub blink_epoch: f64,
    /// Style given to newly typed text; follows the caret.
    pub typing: Style,
    pub fonts: FontBook,
    /// Page scale (screen points per page point) and the page's top-left on screen.
    pub zoom: f32,
    pub origin: Pos2,
    /// Follow the window size until the user zooms by hand.
    pub fit: bool,
    /// Gliding into the fitted position (after zooming back to it), rather than already there.
    pub fit_settling: bool,
    pub ctrl_down: bool,
    /// True while Ctrl is known from its own key events (then only its key release ends it).
    pub ctrl_via_key: bool,
    /// The width of each group of tools (`ui::GROUPS`) as last drawn.
    pub tool_w: [f32; ui::GROUPS],
    /// The second row of tools ("⋯") is open.
    pub more_tools: bool,
    /// Where the toolbar ends below, with its second row if open; the search bar goes under it.
    pub tools_bottom: f32,
    pub path: Option<PathBuf>,
    /// A message to show briefly ("- saved"); the toast takes it from here when it shows it.
    pub status: String,
    /// Animated position in page units. 2.4 means page 2 has slid 40% of the way into the pile behind.
    pub pos: f32,
    /// Page we are moving towards.
    pub target: usize,
    /// The first of the pages just added and turned to: they slide in from the right instead of
    /// slid out of the pile (several, when pages are added faster than they slide in).
    pub slide_in: Option<usize>,
    /// How far a page just taken away (backspaced) has slid out to the right, 0 to 1.
    pub slide_out: Option<f32>,
    /// Page count and target as of the last frame, to notice a page being added.
    pub seen_pages: usize,
    pub seen_target: usize,
    /// While the scrollbar is dragged: where it points, in pages (fractional: between pages).
    pub scrub_to: Option<f32>,
    /// While the scrollbar points ahead, the pages ahead slide out half a page to the left one
    /// after the other, following it: how many pages' worth (2.5: two are out, the third halfway).
    /// Pointing back (negative), the pages behind slide half out of the pile instead.
    pub held: f32,
    /// Pages let go of by the scrollbar, moving into or out of the pile together: from, to, how
    /// far along (0 to 1), and how far they were held out (see `held`).
    pub batch: Option<(usize, usize, f32, f32)>,
    /// Sideways two-finger swipe not yet turned into page moves, and when it last moved.
    pub swipe: f32,
    pub swipe_at: f64,
    /// The pages are moving because of a swipe: they go at half the pace.
    pub swiped: bool,
    pub search: Search,
    /// The note to put the keyboard on (a new one), and which sheet each note's pad shows.
    pub note_focus: Option<u64>,
    pub pads: HashMap<u64, notes::Pad>,
    pub last_page_rect: Rect,
    /// The story's last ask for text input, held through frames that make none (`hold_keyboard`).
    pub ime: Option<egui::output::IMEOutput>,
    /// On a touch screen, whether the writer is writing (tapped the page, the keyboard up), with the
    /// window's least height since: taller again by much, the keyboard was put away.
    pub writing: Option<f32>,
    /// The window's size last frame, to tell a keyboard put away from a phone turned round.
    pub screen: egui::Vec2,
    /// How the screen is held this frame (`ui::held`): the docks and the page's fit follow it.
    pub holding: ui::Held,
    /// The docks are put away this frame: a phone on its side while the writer writes (`ui::Held`).
    pub docks_away: bool,
    /// The caret drawn last frame, the document's version then, and its rectangle on its page in page points.
    pub caret_seen: Option<(usize, u64, Rect)>,
    /// The caret and version the view last kept in sight, and the view's height then (`follow_caret`).
    pub followed: Option<(usize, u64, f32)>,
    /// The stretch the scrollbar's thumb's centre travels, from the first page to the last, as last drawn.
    pub last_track: (Pos2, Pos2),
    /// Textures of the document's pictures, by picture id.
    pub textures: HashMap<u32, egui::TextureHandle>,
    pub startup_file: Option<PathBuf>,
    /// Where the writer was, kept over loading the page again (`again.rs`).
    pub again: again::Again,
    /// The status message being shown (taken from `status`), when it appeared, and the window title last set.
    pub shown_status: String,
    /// Right-click menu of a picture (where it was opened), a picture being dragged, a resize in progress.
    pub pic_menu: Option<Pos2>,
    /// The menu opened this very frame (so the click that opened it is not a click outside).
    pub pic_menu_fresh: bool,
    pub pic_drag: Option<images::PicDrag>,
    /// A selection being dragged out with the mouse, which can carry on over other pages.
    pub sel_drag: Option<editor::SelDrag>,
    /// A finger on the page's text, on a touch screen, and how far it moved the page this frame.
    pub finger: Option<editor::Finger>,
    pub finger_pan: egui::Vec2,
    /// Formatting taken up to copy (the look of the letters, and the paragraph's format in `para`),
    /// put down on the next text selected with the mouse.
    pub brush: Option<Style>,
    pub resize: Option<images::ResizeDrag>,
    pub status_at: f64,
    pub title: String,
    /// The pen is on: dragging on the page draws a loop around text to ask Claude about.
    pub pen: bool,
    /// Claude can be asked (`platform::CLAUDE`): without, its menus and the pen are off.
    pub claude: bool,
    /// How passages are picked with it on: circled with the pen, or selected with the cursor.
    pub picking: claude::Picking,
    pub lasso: Option<claude::Lasso>,
    /// Claude's answer being shown, if any.
    pub answer: Option<claude::Answer>,
    /// The story notes window is open.
    pub story_notes_open: bool,
    /// The scratchpad shows, on the right.
    pub scratchpad_open: bool,
    /// The review and the ideas for what comes next, on the left.
    pub review: review::Review,
    pub ideas: ideas::Ideas,
    /// The scene Claude paints behind the pages, and the panel to describe it.
    pub backdrop: backdrop::Backdrop,
    /// The cast window, and the model sheet being drawn.
    pub cast_panel: cast::CastPanel,
    /// A file dialog waiting for the user to choose.
    pub dialog: Option<fileio::PendingDialog>,
    /// The stories kept in the browser, which saving and opening ask about there.
    pub shelf: shelf::Shelf,
    /// The stories on the shelf kept online too, once signed in (`cloud.rs`, R33).
    pub cloud: cloud::Cloud,
    /// The open story's room, when it is live on several devices (R34).
    pub live: live::Live,
    /// The Print window and what it has chosen.
    pub print: print::Print,
    /// Which story this is, to keep its versions together (`versions.rs`).
    pub story_id: String,
    /// Autosaving and the versions kept.
    pub keep: versions::Keeper,
    /// The story as opened or last saved by hand (a hash and the file's text), to drop changes back to.
    pub as_saved: Option<(u64, String)>,
    /// When that was, in seconds since 1970.
    pub saved_at: Option<u64>,
    /// What the leaving question tells about the story, for the document version it was worked out for.
    pub leave_about: Option<(u64, leave::About)>,
    /// Word counts and today's words towards the daily goal; the Document info window.
    pub words: words::Words,
    /// When the story was begun, in seconds since 1970 (0: not known).
    pub created: u64,
    /// What saving last wrote (or opening read), to notice unsaved changes.
    pub saved_hash: u64,
    /// Opening or closing that waits on the "Save changes?" question, and what to do once saved.
    pub leaving: Option<fileio::Leaving>,
    pub after_save: Option<fileio::Leaving>,
    /// The "Custom spacing" dialog while open (`ui.rs`).
    pub custom_spacing: Option<ui::CustomSpacing>,
    /// The user has said the window may close (changes saved or given up).
    pub may_close: bool,
    /// What was last copied or cut, with its formatting.
    pub clip: Option<editor::Clip>,
    /// Paste as Markdown asked for the clipboard's text, which the browser may give later.
    pub markdown: Option<std::sync::mpsc::Receiver<Option<String>>>,
    /// The text box selected, and whether it is being written in.
    pub boxes: textbox::Boxes,
    /// The welcome page, and the stories opened lately.
    pub start: start::Start,
    /// The cast peeking out from behind the page now and then.
    pub peeks: peek::Peeks,
    /// The colours around the pages, and where the choice is kept.
    pub themes: theme::Themes,
    /// Themes of the writer's own being imported, and the windows about them.
    pub workshop: own::Workshop,
    /// The "Make a theme with Claude" window (R36).
    pub making: making::Making,
    pub gallery: gallery::Gallery,
    /// Where the page bar is docked, and where that is kept.
    pub bar: ui::BarPlace,
    /// What grows and flies in the Magic Garden theme, and what builds in the Magic City.
    pub eggs: eggs::Eggs,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let mut fonts = FontBook::new();
        let default = fonts.preferred_default();
        fonts.ensure(ctx, &default, true);
        let typing = Style::new(&default);
        let mut doc = Doc::new();
        doc.flow.styles = vec![typing.clone()];
        let mut app = Self {
            doc,
            appearance: Appearance::Book,
            caret: 0,
            anchor: 0,
            want_x: None,
            prefer_next: true,
            blink_epoch: 0.0,
            typing,
            fonts,
            zoom: 1.0,
            // Far down: fitted, a page taller than the view (on a phone) comes to rest with its top in sight.
            origin: Pos2::new(0.0, 1e6),
            fit: true,
            fit_settling: false,
            ctrl_down: false,
            ctrl_via_key: false,
            tool_w: [0.0; ui::GROUPS],
            more_tools: false,
            tools_bottom: 0.0,
            path: None,
            status: String::new(),
            pos: 0.0,
            target: 0,
            slide_in: None,
            slide_out: None,
            seen_pages: 0,
            seen_target: 0,
            scrub_to: None,
            held: 0.0,
            batch: None,
            swipe: 0.0,
            swipe_at: 0.0,
            swiped: false,
            search: Search::default(),
            note_focus: None,
            pads: HashMap::new(),
            last_page_rect: Rect::NOTHING,
            clip: None,
            markdown: None,
            last_track: (Pos2::ZERO, Pos2::ZERO),
            caret_seen: None,
            followed: None,
            ime: None,
            writing: None,
            screen: egui::Vec2::ZERO,
            holding: ui::Held::Desk,
            docks_away: false,
            textures: HashMap::new(),
            startup_file: None,
            again: again::Again::new(),
            shown_status: String::new(),
            pic_menu: None,
            pic_menu_fresh: false,
            pic_drag: None,
            sel_drag: None,
            finger: None,
            finger_pan: egui::Vec2::ZERO,
            brush: None,
            resize: None,
            status_at: f64::NEG_INFINITY,
            title: String::new(),
            pen: false,
            claude: platform::CLAUDE,
            picking: claude::Picking::Circle,
            lasso: None,
            answer: None,
            story_notes_open: false,
            scratchpad_open: false,
            review: review::Review::default(),
            ideas: ideas::Ideas::default(),
            backdrop: backdrop::Backdrop::default(),
            cast_panel: cast::CastPanel::default(),
            dialog: None,
            shelf: shelf::Shelf::new(),
            cloud: cloud::Cloud::new(),
            live: live::Live::new(),
            print: print::Print::new(),
            story_id: versions::new_id(),
            keep: versions::Keeper::new(),
            as_saved: None,
            saved_at: None,
            leave_about: None,
            words: words::Words::new(),
            created: platform::since_epoch().as_secs(),
            saved_hash: 0,
            leaving: None,
            after_save: None,
            custom_spacing: None,
            may_close: false,
            boxes: textbox::Boxes::default(),
            start: start::Start::new(),
            peeks: peek::Peeks::default(),
            themes: theme::Themes::new(),
            workshop: own::Workshop::default(),
            making: making::Making::default(),
            gallery: gallery::Gallery::default(),
            bar: ui::BarPlace::new(),
            eggs: eggs::Eggs::default(),
        };
        app.saved_hash = app.content_hash();
        app
    }

    /// The file's name without its ending, or "Untitled".
    pub fn doc_name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_stem()).map_or("Untitled".to_owned(), |n| n.to_string_lossy().into_owned())
    }

    /// The document name goes in the window title; messages ("saved", errors) show briefly above the page bar.
    fn update_title_and_toast(&mut self, ui: &egui::Ui, area: Rect) {
        let ctx = ui.ctx();
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or("Untitled".to_owned(), |n| n.to_string_lossy().into_owned());
        let title = format!("{name} \u{2014} Caprice");
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        let now = ctx.input(|i| i.time);
        // Taken out of `status`, so the same message set again ("saved" twice) shows again.
        if !self.status.is_empty() {
            self.shown_status = std::mem::take(&mut self.status);
            self.status_at = now;
        }
        let age = now - self.status_at;
        let text = self.shown_status.trim_start_matches(['-', ' ']).to_owned();
        // A long message (a limit of the server's, with when it lifts) stays long enough to be read.
        let show_for = (4.0 + text.chars().count() as f64 / 40.0).min(12.0);
        if !text.is_empty() && age < show_for {
            let fade = (((show_for - age) / 0.6) as f32).clamp(0.0, 1.0);
            // Wrapped to the window, never wider than a comfortable line, so no end of it is cut off.
            let wrap = (area.width() - 56.0).clamp(120.0, 640.0);
            let font = egui::FontId::proportional(13.0);
            let galley = ui.painter().layout(text, font, theme::pal().text.gamma_multiply(fade), wrap);
            let size = galley.size() + egui::vec2(28.0, 14.0);
            let above = if self.bar.side == ui::BarSide::Bottom { ui::DOCK_H } else { 0.0 };
            // Its bottom where a one-line message's is, so more lines grow upwards, not over the bar.
            let bottom = area.bottom() - ui::DOCK_GAP - above - 10.0;
            let pill = Rect::from_center_size(egui::pos2(area.center().x, bottom - size.y / 2.0), size);
            ui.painter().rect_filled(pill, 12.0, theme::pal().dock.gamma_multiply(fade));
            ui.painter().rect_stroke(pill, 12.0, egui::Stroke::new(1.0, theme::pal().dock_edge.gamma_multiply(fade)), egui::StrokeKind::Inside);
            ui.painter().galley(pill.center() - galley.size() / 2.0, galley, theme::pal().text);
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Go to page `to`: the pages in between slide into, or out of, the pile behind one by one.
    pub fn go_to_page(&mut self, ctx: &egui::Context, to: usize) {
        let to = to.min(self.last());
        if to != self.target {
            self.turn_to(ctx, to, false);
        }
    }

    /// The page letting go of the scrollbar goes to: any page it has begun to slide out.
    pub fn scrub_page(&self) -> Option<usize> {
        let here = self.target as f32;
        let to = self.scrub_to.map(|at| {
            let pages = ((at - here).abs() - 0.15).ceil().max(0.0);
            if at > here { here + pages } else { here - pages }
        });
        to.map(|p| (p.max(0.0) as usize).min(self.last()))
    }

    /// Let go of the scrollbar pointing at page `to`: the pages held out move there together.
    pub fn let_go_to(&mut self, ctx: &egui::Context, to: usize) {
        if to != self.target {
            self.batch_to(|app| app.turn_to(ctx, to, false));
        }
    }

    /// Put the caret at `c`, the pages between here and its page moving there together, on from
    /// where the scrollbar holds them, if it does.
    pub fn batch_to_caret(&mut self, ctx: &egui::Context, c: usize) {
        self.batch_to(|app| app.set_caret(ctx, c, false));
    }

    /// Flip pages by `go`, the pages between here and there moving together.
    fn batch_to(&mut self, go: impl FnOnce(&mut Self)) {
        let from = self.target;
        go(self);
        let to = self.target;
        if to == from {
            return;
        }
        let held = std::mem::take(&mut self.held);
        let held = if (to > from) == (held > 0.0) { held } else { 0.0 };
        self.batch = Some((from, to, 0.0, held));
        self.pos = to as f32;
    }

    /// Move the pages let go of along.
    fn animate_batch(&mut self, ui: &egui::Ui) {
        let Some((from, to, s, held)) = self.batch else { return };
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        let s = s + dt / 0.6;
        // Done, or another way of moving took over.
        self.batch = (s < 1.0 && self.target == to).then_some((from, to, s, held));
        ui.ctx().request_repaint();
    }

    /// Slide the pages out one after the other while the dragged scrollbar points away from the
    /// page, following it; they go back when it points here again.
    fn animate_held(&mut self, ui: &egui::Ui) {
        let here = self.target as f32;
        let settled = self.batch.is_none() && self.pos == here && self.appearance == Appearance::Paperstack;
        let goal = match self.scrub_to {
            Some(at) if settled => (at - here).clamp(-here, self.last() as f32 - here),
            _ => 0.0,
        };
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        self.held += (goal - self.held) * (1.0 - (-dt / 0.06).exp());
        if (goal - self.held).abs() < 0.003 {
            self.held = goal;
        } else {
            ui.ctx().request_repaint();
        }
    }

    /// Move a page that was taken away further out to the right, at the pace of a flip.
    fn animate_slide_out(&mut self, ui: &egui::Ui) {
        let Some(s) = self.slide_out else { return };
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        // As unhurried as a new page arriving, since the page before comes back with it.
        let speed = book::NEW_PAGE_PACE;
        let s = s + speed * dt;
        self.slide_out = (s < 1.0).then_some(s);
        ui.ctx().request_repaint();
    }

    /// Whether page `base + 1` slides in over `base` (it was just added) rather than slid out of the pile.
    fn slides_in(&self, base: usize) -> bool {
        self.slide_in.is_some_and(|s| base + 1 >= s)
    }

    fn animate(&mut self, ui: &egui::Ui) {
        if self.appearance == Appearance::Book {
            return self.animate_book(ui);
        }
        let goal = self.target as f32;
        let diff = goal - self.pos;
        if diff.abs() < 0.002 {
            self.pos = goal;
            self.swiped = false;
            return;
        }
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        // Pages per second, by whole pages left: one page eases by itself, many go by quickly.
        let mut speed = (diff.abs().ceil() * 2.75).max(2.2);
        if self.slides_in(self.pos.floor() as usize) {
            // A new page is something to watch arrive, as in a book.
            speed = book::NEW_PAGE_PACE * diff.abs().ceil();
        } else if self.swiped {
            speed /= 2.0;
        }
        let step = speed * dt;
        self.pos = if diff.abs() <= step { goal } else { self.pos + step * diff.signum() };
        ui.ctx().request_repaint();
    }

    /// In a book, the dragged scrollbar moves the pages itself; otherwise each turn eases by
    /// itself, as fast forwards as backwards (the slow slide into the pile comes at its other end).
    fn animate_book(&mut self, ui: &egui::Ui) {
        self.swiped = false;
        if self.scrub_to.is_some() {
            return;
        }
        let target = self.target as f32;
        let diff = target - self.pos;
        if diff.abs() < 0.002 {
            self.pos = target;
            return;
        }
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        let mut speed = (diff.abs().ceil() * 2.75).clamp(2.2, 14.0);
        let base = self.pos.floor();
        if self.slides_in(base as usize) {
            // A new page is something to watch arrive; several added quickly still come in about as long.
            speed = book::NEW_PAGE_PACE * diff.abs().ceil();
        } else if self.pos - base >= book::TURN {
            speed /= 2.0; // a turned page slides onto the pile at half the pace
        }
        let step = speed * dt;
        self.pos = if diff.abs() <= step { target } else { self.pos + step * diff.signum() };
        ui.ctx().request_repaint();
    }
}

impl eframe::App for App {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.logic();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    /// Whatever was said about saving, a version of the story is kept.
    fn on_exit(&mut self) {
        self.keep_now();
    }
}

impl App {
    /// What is done each frame before it is drawn, and also while the page is hidden, when no
    /// frame is drawn (in the browser): looking after the story as the page goes (R31).
    fn logic(&mut self) {
        self.page_hidden(platform::page_hidden());
        platform::warn_on_leaving(self.keep.has_changes());
        self.tend_cloud();
        self.live_hidden();
        self.start_again_if_lost();
    }

    /// One frame of the whole app (separate from `eframe::App::ui` so tests can drive it).
    fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        self.eggs.desk = area;
        // Not while a field in a window has the keys: the toolbar may have opened it (the search).
        self.holding = ui::held(&ctx, area);
        self.docks_away = self.holding == ui::Held::Sideways && self.writing_by_finger(&ctx) && !ctx.egui_wants_keyboard_input();
        platform::keep_awake(&ctx);
        self.themes.show(&ctx);
        theme::paint_desk(ui.painter(), area);

        // Pages measured before a font of theirs could be drawn are measured again with it (R21).
        if self.fonts.activate_pending(&ctx) {
            self.doc.full_paginate(&ctx, &self.typing);
        }
        if let Some(path) = self.startup_file.take() {
            self.open_path(&ctx, path);
        }
        self.come_back(&ctx);
        self.poll_dialog(&ctx);
        self.tend_markdown(&ctx);
        self.tend_workshop(&ctx);
        self.tend_making(&ctx);
        self.tend_gallery(&ctx);
        self.cloud_frame(&ctx);
        self.live_frame(&ctx);
        self.guard_close(&ctx);
        self.ensure_textures(&ctx);
        // The browser's back button (a phone's) closes the story, as "Close story" does (R27).
        if platform::went_back() && !self.start.open && self.leaving.is_none() && self.dialog.is_none() {
            self.close_story(&ctx);
        }
        platform::story_shown(!self.start.open);
        // Opened without a file, the welcome page stands in for the desk until a story is chosen.
        if self.start.open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                self.open(&ctx);
            }
            self.welcome(ui);
            // In the browser, "Open another…" asks the shelf: its window shows over the welcome too.
            self.shelf_window(&ctx);
            self.cloud_window(&ctx);
            self.update_title_and_toast(ui, area);
            return;
        }
        if self.leaving.is_none() && self.custom_spacing.is_none() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
                self.save(&ctx, false);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                self.open(&ctx);
            }
            // Not with Shift: Ctrl+Shift+P takes up the pen.
            if ctx.input_mut(|i| !i.modifiers.shift && i.consume_key(Modifiers::COMMAND, Key::P)) {
                self.open_print(&ctx);
            }
        }

        if self.custom_spacing.is_none() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
                self.open_search();
            }
            // Ctrl even on a Mac, where Cmd+H hides the app (Word on a Mac takes Ctrl+H too).
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::H)) {
                self.open_replace();
            }
        }

        if self.leaving.is_none() && self.custom_spacing.is_none() && !self.making.is_sketching(self.holding) {
            self.process_input(&ctx);
            self.swipe_pages(&ctx, area);
        }

        // Pages can disappear (backspacing away a break), so keep the position valid.
        self.target = self.target.min(self.last());
        let pages = self.doc.pages();
        if pages > self.seen_pages && self.target == self.seen_target + 1 {
            self.slide_in = Some(self.slide_in.map_or(self.target, |s| s.min(self.target)));
        } else if pages < self.seen_pages && self.target + 1 == self.seen_target {
            // The page was taken away: it slides out to the right, uncovering the one before.
            self.slide_out = Some(0.0);
            self.slide_in = None;
            self.pos = self.target as f32;
        }
        (self.seen_pages, self.seen_target) = (pages, self.target);
        self.animate(ui);
        if self.pos == self.target as f32 {
            self.slide_in = None;
        }
        self.animate_slide_out(ui);
        self.animate_batch(ui);
        self.animate_pads(ui);
        self.update_backdrop(&ctx);
        self.update_lift(&ctx);
        self.pos = self.pos.clamp(0.0, self.last() as f32);

        let page_rect = self.page_rect(&ctx, area);
        self.last_page_rect = page_rect;
        // On the desk, behind every page (`eggs.rs`).
        self.grow_garden();
        self.draw_garden(ui, area, page_rect);
        self.draw_city(ui, area, page_rect);
        self.draw_sea(ui, area, page_rect);
        self.draw_forest(ui, area, page_rect);
        self.draw_reef(ui, area, page_rect);
        self.draw_snow(ui, area, page_rect);
        self.draw_vineyard(ui, area, page_rect);
        self.draw_own(ui, area, page_rect);
        let base = self.pos.floor() as usize;
        let t = self.pos - base as f32;
        self.animate_held(ui);

        if self.start.in_air(ctx.input(|i| i.time)) {
            // The sheet chosen on the welcome is on its way here: it becomes the page when it lands.
            // Painting the desk over the page instead was a block of its own on a shaded desk.
        } else if let Some((from, to, s, held)) = self.batch {
            // Pages let go of by the scrollbar, moving together.
            self.batch_pages(ui, page_rect, from, to, s, held);
        } else if self.held != 0.0 && self.pos == self.target as f32 {
            // Held out by the scrollbar.
            self.held_pages(ui, page_rect, self.held);
        } else if t < 1e-3 || base >= self.last() {
            let i = (self.pos.round() as usize).min(self.last());
            if i != self.target {
                // Passing by: just the page.
                self.stack(ui.painter(), page_rect, i, self.last() - i);
                self.static_page(ui, page_rect, i);
            } else if let Some(s) = self.slide_out {
                // The page before lies in the pile (turned over, in a book), so it comes back over the
                // page that slides out, its post-its with it; it is editable once it lies flat.
                let to_right = area.right() + 40.0 - page_rect.left();
                if self.appearance == Appearance::Book {
                    self.book_slide_out(ui, page_rect, i, s, to_right);
                } else {
                    self.paper_slide_out(ui, page_rect, i, s, to_right);
                }
            } else {
                // Settled: this page is editable.
                self.stack(ui.painter(), page_rect, i, self.last() - i);
                // A post-it of a covered page takes clicks where it shows, under the page's own widgets.
                for (id, _, r) in self.pile_note_hits(&ctx, page_rect, i, self.last() - i) {
                    let resp = ui.interact(r, egui::Id::new(("pile_note", id)), egui::Sense::click());
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Go to this note").clicked() {
                        self.go_to_note(&ctx, id);
                    }
                }
                // Someone of the cast may be behind the page, peeking out (`peek.rs`).
                self.update_peeks(&ctx, i);
                self.draw_peek(ui, page_rect, i, true);
                Self::paper(ui.painter(), page_rect);
                ui.painter().extend(self.backdrop_shapes(&ctx, i, page_rect, &|p| p, 1.0, 1.0));
                self.draw_bands(ui, page_rect, i);
                self.text_boxes_behind(ui, page_rect, i);
                self.editor_surface(ui, page_rect, i, !self.circling());
                self.text_boxes(ui, page_rect, i);
                self.draw_notes(ui, page_rect, i);
                self.draw_peek(ui, page_rect, i, false);
                self.draw_carrier(ui, page_rect, i);
                self.pen_surface(ui, page_rect, i);
            }
        } else if self.slides_in(base) && self.appearance == Appearance::Book {
            // A new page comes in from beyond the right edge of the window while the old one turns
            // over onto the pile, taking its post-its with it.
            let from_right = area.right() + 40.0 - page_rect.left();
            self.book_slide_in(ui, page_rect, base, t, from_right);
        } else if self.appearance == Appearance::Book {
            // Mid-turn: page `base` turns over, revealing `base + 1`, or back.
            self.book_turn(ui, page_rect, base, t);
        } else {
            // Between pages: page `base` slides off `base + 1` into the back of the pile behind, or
            // out of it. A new page comes in from beyond the right edge of the window meanwhile,
            // the old one going into the pile as on any page forward, its post-its with it.
            let back = (self.target as f32) < self.pos;
            let mut next = page_rect;
            if self.slides_in(base) {
                let ease = |s: f32| s * s * (3.0 - 2.0 * s);
                let from_right = area.right() + 40.0 - page_rect.left();
                next = page_rect.translate(egui::vec2(from_right * (1.0 - ease(t)), 0.0));
            }
            let ahead = self.last() - base - 1;
            self.slide_page(ui, page_rect, base, t, back, ahead, &|| self.static_page(ui, next, base + 1));
        }

        self.pan_with_ctrl(ui, area);
        self.update_title_and_toast(ui, area);
        self.format_bar(ui, area);
        self.page_bar(ui, area);
        self.search_bar(ui, area);
        self.picture_menu(&ctx);
        self.answer_panel(&ctx);
        self.story_notes_window(&ctx);
        self.scratchpad(&ctx);
        self.print_window(&ctx);
        self.versions_window(&ctx);
        self.shelf_window(&ctx);
        self.cloud_window(&ctx);
        self.workshop_windows(&ctx);
        self.making_window(&ctx);
        self.gallery_window(&ctx);
        self.info_window(&ctx);
        self.keep_safe(&ctx);
        self.track_words(&ctx);
        self.review_window(&ctx);
        self.ideas_window(&ctx);
        self.scene_panel(&ctx);
        self.live_bar(&ctx);
        self.scene_list(&ctx);
        self.cast_window(&ctx);
        self.custom_spacing_modal(&ctx);
        self.unsaved_prompt(&ctx);
        self.welcome_leaving(ui);
        self.hold_keyboard(&ctx);
        self.live_check(&ctx);
    }

    /// The story asks for text input (in the browser, the phone's keyboard) only while the editable
    /// page draws its caret, so a frame without it (a page sliding in or turning, pages moved by
    /// the scrollbar) dropped the keyboard, to bring it straight back once the page lay still.
    /// Asked for again where the caret last was, it stays up, until a field in a window takes the
    /// keys, which asks for its own.
    ///
    /// On a touch screen the story asks only while the writer writes: from a tap on the page (or
    /// letters typed) until they put the keyboard away, which with `interactive-widget` in the
    /// page's viewport makes the window taller again at the same width. Asked all the time, the
    /// keyboard came back on every touch that ended (eframe gives its text field the focus again
    /// then, for iOS), a button or a pinch, however often it was put away.
    fn hold_keyboard(&mut self, ctx: &egui::Context) {
        let screen = ctx.content_rect().size();
        let typed = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Ime(_))));
        if typed && self.writing.is_none() {
            self.writing = Some(screen.y);
        }
        if let Some(least) = &mut self.writing {
            if screen.x != self.screen.x {
                *least = screen.y; // turned round: the keyboard is as it was
            } else if screen.y > *least + 120.0 {
                self.writing = None;
            } else {
                *least = least.min(screen.y);
            }
        }
        self.screen = screen;

        let asked = ctx.output(|o| o.ime);
        if ctx.egui_wants_keyboard_input() {
            self.ime = None;
        } else if self.writing.is_none() && ctx.input(|i| i.has_touch_screen()) {
            self.ime = None;
            ctx.output_mut(|o| o.ime = None);
        } else if asked.is_some() {
            self.ime = asked;
        } else if let Some(ime) = self.ime {
            ctx.output_mut(|o| o.ime = Some(ime));
        }
    }
}

#[cfg(test)]
// Tests run only on the desktop, where these are what `platform` uses anyway.
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    struct Harness {
        ctx: egui::Context,
        app: App,
        time: f64,
        mods: Modifiers,
        /// The widgets of the last frame as a screen reader sees them, once `click_widget` asked for them.
        access: Option<egui::accesskit::TreeUpdate>,
        /// What the last frame painted.
        painted: Vec<egui::epaint::ClippedShape>,
        /// The window's width, and its height.
        width: f32,
        height: f32,
        /// Whether each frame asked for text input (a phone's keyboard), the last frame last.
        ime: Vec<bool>,
        /// The size of the screen the window is on, when the system tells it (a phone's: `ui::Held`).
        monitor: Option<egui::Vec2>,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            apply_theme(&ctx);
            let mut app = App::new(&ctx);
            // Nothing written behind a test's back: the tests about it turn these on.
            (app.keep.autosave, app.keep.dir, app.words.file, app.start.file) = (false, None, None, None);
            app.start.recent.clear();
            app.words.progress = Default::default();
            app.themes = theme::Themes::kept_in(None);
            app.bar = ui::BarPlace::kept_in(None);
            app.again = again::Again::kept_in(None);
            Self { ctx, app, time: 0.0, mods: Modifiers::NONE, access: None, painted: Vec::new(), width: 1240.0, height: 900.0, ime: Vec::new(), monitor: None }
        }

        fn frames(&mut self, n: usize, events: Vec<egui::Event>, modifiers: Modifiers) {
            for k in 0..n {
                self.time += 1.0 / 60.0;
                // Wide enough for the whole toolbar unless a test says otherwise, so its menus are there to
                // click without sliding it.
                let mut input = egui::RawInput {
                    time: Some(self.time),
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(self.width, self.height))),
                    ..Default::default()
                };
                input.viewports.entry(egui::ViewportId::ROOT).or_default().monitor_size = self.monitor;
                if modifiers != self.mods {
                    self.mods = modifiers;
                    input.events.push(egui::Event::ModifiersChanged(modifiers));
                }
                if k == 0 {
                    input.events.extend(events.clone());
                }
                let app = &mut self.app;
                // As eframe runs a frame: the logic, then the drawing.
                let mut out = self.ctx.run_ui(input, |ui| {
                    app.logic();
                    app.frame(ui);
                });
                out.textures_delta.clear();
                self.access = out.platform_output.accesskit_update.take().or(self.access.take());
                self.painted = std::mem::take(&mut out.shapes);
                self.ime.push(out.platform_output.ime.is_some());
            }
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            let e = egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
            self.frames(1, vec![e], modifiers);
            self.frames(3, vec![], Modifiers::NONE);
        }

        fn type_text(&mut self, text: &str) {
            self.frames(1, vec![egui::Event::Text(text.to_owned())], Modifiers::NONE);
            self.frames(2, vec![], Modifiers::NONE);
        }
    }

    #[test]
    fn enter_after_a_chapter_title_goes_on_in_ordinary_text() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Chapter One");
        let ctx = h.ctx.clone();
        h.app.set_para(&ctx, |p| p.set_chapter_title(true));
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("It was dark.");
        let d = &h.app.doc;
        assert_eq!(d.flow.text, "Chapter One\nIt was dark.\n");
        assert!(d.para_attrs_at(0).is_chapter_title() && d.para_attrs_at(0).align == model::Align::Center);
        assert_eq!(d.para_attrs_at(12), model::ParaAttrs::default());
        // One undo takes the text back, the next the paragraph break, leaving the title as it was.
        h.key(Key::Z, Modifiers::COMMAND);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.app.doc.flow.text, "Chapter One\n");
        assert!(h.app.doc.para_attrs_at(0).is_chapter_title());

        // Enter inside a title splits it into two titles, like any other paragraph format.
        h.key(Key::ArrowLeft, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE);
        assert!(h.app.doc.para_attrs_at(0).is_chapter_title() && h.app.doc.para_attrs_at(12).is_chapter_title());
    }

    #[test]
    fn up_and_down_from_the_start_of_a_wrapped_line_move_one_line() {
        let mut h = Harness::new();
        paragraphs_over_pages(&mut h);
        let ctx = h.ctx.clone();
        let rows = h.app.doc.layout_page(&ctx, 0, 1.0, &[]).rows();
        let starts: Vec<usize> = rows.iter().filter(|r| r.para == rows[0].para).map(|r| r.start).take(4).collect();
        assert_eq!(starts.len(), 4, "the first paragraph wraps");
        // The caret at the start of the second line, where the first one wraps.
        h.app.set_caret(&ctx, starts[1], false);
        h.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(h.app.caret, starts[2], "down to the third line, not stuck");
        h.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(h.app.caret, starts[3]);
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(h.app.caret, starts[2], "up one line, not two");
        h.key(Key::ArrowUp, Modifiers::NONE);
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(h.app.caret, starts[0]);
        // End on the line the caret starts goes to that line's end.
        h.app.set_caret(&ctx, starts[1], false);
        h.key(Key::End, Modifiers::NONE);
        assert!(h.app.caret > starts[1] && h.app.caret <= starts[2], "{} in {:?}", h.app.caret, starts);
    }

    /// How the words `words` were last painted: in italics (a slanted or italic face), and their colour.
    fn painted_look(h: &Harness, words: &str) -> Option<(bool, egui::Color32)> {
        h.painted.iter().find_map(|cs| {
            let egui::Shape::Text(t) = &cs.shape else { return None };
            let job = &t.galley.job;
            let s = job.sections.iter().find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == words)?;
            let italic_face = matches!(&s.format.font_id.family, egui::FontFamily::Name(n) if n.ends_with(":italic"));
            Some((s.format.italics || italic_face, s.format.color))
        })
    }

    #[test]
    fn italic_and_coloured_text_is_drawn_saved_and_exported() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Plain words and red italic words.");
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 16, false);
        h.app.set_caret(&ctx, 26, true);
        h.key(Key::I, Modifiers::COMMAND);
        h.click_widget("Text colour");
        h.click_widget("Red");
        h.frames(2, vec![], Modifiers::NONE);
        let red = egui::Color32::from_rgb(205, 40, 40);
        assert_eq!(painted_look(&h, "red italic"), Some((true, red)));
        assert_eq!(painted_look(&h, "Plain words and "), Some((false, theme::INK)), "the rest as it was");

        // Kept in the file, and in Word.
        let other = h.reopened("italic-colour");
        let st = &other.app.doc.flow.styles[20];
        assert!(st.italic && st.color == Some([205, 40, 40]) && !other.app.doc.flow.styles[10].italic);
        let docx = crate::export::to_docx(&h.app.doc).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        let run = xml.split("<w:r>").find(|r| r.contains(">red italic<")).expect("a run of its own");
        assert!(run.contains("<w:i/>") && run.contains("<w:color w:val=\"CD2828\"/>"), "{run}");

        // Taken off again: Ctrl+I, and the usual ink.
        h.key(Key::I, Modifiers::COMMAND);
        h.click_widget("Text colour");
        h.click_widget("Black");
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(painted_look(&h, "Plain words and red italic words."), Some((false, theme::INK)));
    }

    #[test]
    fn formatting_copied_from_one_place_goes_onto_the_text_selected_next_and_whole_paragraphs_take_its_alignment() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        // Paragraphs at 0..16, 17..39 and 40..50.
        h.type_text("A red bold line.\nSome plain words here.\nLast line.");
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 2, false);
        h.app.set_caret(&ctx, 10, true);
        h.key(Key::B, Modifiers::COMMAND);
        h.key(Key::E, Modifiers::COMMAND);
        h.click_widget("Text colour");
        h.click_widget("Red");
        let red = egui::Color32::from_rgb(205, 40, 40);

        // Taken up at the caret, put down on the words selected next: their letters only.
        h.app.set_caret(&ctx, 4, false);
        h.click_widget("Copy formatting");
        let layout = h.app.page_layout(&ctx, 0, 1.0);
        let at = |c| layout.caret_rect(c, true).center().to_vec2();
        h.drag_in_page(at(22), at(33));
        assert_eq!(h.app.selection(), (22, 33));
        assert_eq!(painted_look(&h, "plain words"), Some((false, red)));
        let st = &h.app.doc.flow.styles;
        assert!(st[22].bold && st[32].bold && !st[21].bold && !st[33].bold);
        assert_eq!(h.app.doc.para_attrs_at(22).align, model::Align::Left, "not the whole paragraph");
        assert!(h.app.brush.is_none(), "used once");

        // A paragraph selected whole takes the paragraph's format too.
        h.app.set_caret(&ctx, 4, false);
        h.click_widget("Copy formatting");
        h.drag_in_page(at(40), at(50));
        assert_eq!(painted_look(&h, "Last line."), Some((false, red)));
        assert_eq!(h.app.doc.para_attrs_at(45).align, model::Align::Center);

        // A click paints the word under it, in one undo step.
        h.app.set_caret(&ctx, 4, false);
        h.click_widget("Copy formatting");
        h.click_in_page(at(19));
        assert!((17..21).all(|c| h.app.doc.flow.styles[c].bold) && !h.app.doc.flow.styles[21].bold);
        h.key(Key::Z, Modifiers::COMMAND);
        assert!((17..21).all(|c| !h.app.doc.flow.styles[c].bold), "undone at once");
        assert_eq!(h.text(), "A red bold line.\nSome plain words here.\nLast line.");

        // Put down with Escape, a selection is only a selection.
        h.app.set_caret(&ctx, 4, false);
        h.click_widget("Copy formatting");
        h.key(Key::Escape, Modifiers::NONE);
        h.drag_in_page(at(17), at(21));
        assert!(!h.app.doc.flow.styles[18].bold);
    }

    #[test]
    fn formatting_copied_from_the_story_goes_onto_a_text_box_clicked() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Bold words.");
        let b = h.new_text_box("Simple", "In the box");
        h.click_in_page(egui::vec2(5.0, 400.0));
        assert_eq!(h.app.boxes.selected, None);
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 0, false);
        h.app.set_caret(&ctx, 4, true);
        h.key(Key::B, Modifiers::COMMAND);
        h.click_widget("Copy formatting");
        h.click_widget("Text colour");
        h.click_widget("Red");
        assert!(h.app.brush.as_ref().is_some_and(|s| s.bold && s.color.is_none()), "taken up before the colour");
        h.press_at(h.on_page(b.pos + egui::vec2(20.0, 12.0)), true);
        h.press_at(h.on_page(b.pos + egui::vec2(20.0, 12.0)), false);
        h.frames(2, vec![], Modifiers::NONE);
        let st = &h.app.doc.boxes[0].style;
        assert!(st.bold && st.color.is_none() && h.app.brush.is_none(), "{st:?}");
        assert_eq!(h.app.doc.boxes[0].text, "In the box");
    }

    #[test]
    fn any_colour_can_be_picked_and_black_goes_back_to_the_usual_ink() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Some words here.");
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 5, false);
        h.app.set_caret(&ctx, 10, true);
        h.click_widget("Text colour");
        h.click_widget("Other colour");
        h.frames(20, vec![], Modifiers::NONE); // the section folds open
        // The picker is in the popup itself: its square of saturation and brightness, dragged across.
        let nodes = h.access.as_ref().unwrap().nodes.clone();
        let side = |a: f64, b: f64| (b - a - 100.0).abs() < 1.0;
        let square = nodes.iter().filter_map(|(_, n)| n.bounds()).find(|b| side(b.x0, b.x1) && side(b.y0, b.y1));
        let r = square.expect("the picker shows in the popup");
        let at = |fx: f64, fy: f64| egui::pos2((r.x0 + (r.x1 - r.x0) * fx) as f32, (r.y0 + (r.y1 - r.y0) * fy) as f32);
        h.press_at(at(0.5, 0.5), true);
        for k in 1..=10 {
            h.frames(1, vec![egui::Event::PointerMoved(at(0.5 + 0.045 * k as f64, 0.5 - 0.045 * k as f64))], Modifiers::NONE);
        }
        h.press_at(at(0.95, 0.05), false);
        h.frames(2, vec![], Modifiers::NONE);
        let picked = h.app.doc.flow.styles[6].color.expect("a colour of its own");
        let [r_, g, b] = picked;
        assert!(r_.max(g).max(b) - r_.min(g).min(b) > 100, "a strong colour, not near black: {picked:?}");
        assert_eq!(painted_look(&h, "words"), Some((false, egui::Color32::from_rgb(r_, g, b))));
        assert!(h.app.doc.flow.styles[4].color.is_none(), "only the selection");
        // Dragging through colours is one step to undo.
        h.key(Key::Z, Modifiers::COMMAND);
        assert!(h.app.doc.flow.styles[6].color.is_none(), "undone at once: {:?}", h.app.doc.flow.styles[6].color);
        h.key(Key::Z, Modifiers::SHIFT | Modifiers::COMMAND);

        // Black, first in the palette, is the usual ink again. (The popup stays open while a colour
        // is picked in it, to try another.)
        h.app.set_caret(&ctx, 5, false);
        h.app.set_caret(&ctx, 10, true);
        if !egui::Popup::is_any_open(&h.ctx) {
            h.click_widget("Text colour");
        }
        h.click_widget("Black");
        assert!(h.app.doc.flow.styles[6].color.is_none());
        assert_eq!(painted_look(&h, "Some words here."), Some((false, theme::INK)));
    }

    #[test]
    fn a_colour_chosen_for_typing_goes_on_to_the_next_line() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Black words.");
        h.key(Key::Enter, Modifiers::NONE);
        h.click_widget("Text colour");
        h.click_widget("Red");
        h.key(Key::B, Modifiers::COMMAND);
        h.type_text("Red words.");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Still red.");
        // And an Enter straight after choosing it, before typing anything.
        h.key(Key::Enter, Modifiers::NONE);
        h.click_widget("Text colour");
        h.click_widget("Blue");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Blue.");
        let red = egui::Color32::from_rgb(205, 40, 40);
        assert_eq!(painted_look(&h, "Black words."), Some((false, theme::INK)));
        assert_eq!(painted_look(&h, "Red words."), Some((false, red)));
        assert_eq!(painted_look(&h, "Still red."), Some((false, red)), "the new line goes on in red");
        assert!(h.app.doc.flow.styles[h.app.doc.flow.text.find("Still").unwrap()].bold, "and bold");
        assert_eq!(painted_look(&h, "Blue."), Some((false, egui::Color32::from_rgb(35, 90, 200))));
    }

    #[test]
    fn arrow_keys_treat_a_drop_cap_and_the_line_beside_it_as_one_line() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Chapter One");
        let ctx = h.ctx.clone();
        h.app.set_para(&ctx, |p| p.set_chapter_title(true));
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(6));
        let setup = model::PageSetup { drop_cap_lines: 3, ..h.app.doc.setup.clone() };
        h.app.set_setup(&ctx, setup);
        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let beside = layout.paras.iter().find(|p| p.beside).expect("the chapter has a drop cap");
        let rows: Vec<(usize, usize)> = layout.rows().iter().filter(|r| r.para == 2).map(|r| (r.start, r.end)).collect();
        let line = |c: usize| rows.iter().position(|&(s, e)| (s..e).contains(&c));

        // From the middle of the second line beside the cap: up to the first, then to the title.
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, rows[1].0 + 3, false);
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(line(h.app.caret), Some(0), "the first line beside the cap: {}", h.app.caret);
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert!(h.app.caret < 12, "the title: {}", h.app.caret);
        // And down again, past the cap, line by line.
        h.key(Key::ArrowDown, Modifiers::NONE);
        assert!(h.app.caret == 12 || line(h.app.caret) == Some(0), "the cap's line: {}", h.app.caret);
        h.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(line(h.app.caret), Some(1), "{}", h.app.caret);
        assert!(beside.galley.rows.len() == 3);
    }

    /// A chapter with a drop cap three lines deep, beginning "It was nearly midnight."; the caret after it.
    fn short_paragraph_beside_a_cap(h: &mut Harness) {
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Chapter One");
        let ctx = h.ctx.clone();
        h.app.set_para(&ctx, |p| p.set_chapter_title(true));
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("It was nearly midnight.");
        let setup = model::PageSetup { drop_cap_lines: 3, ..h.app.doc.setup.clone() };
        h.app.set_setup(&ctx, setup);
    }

    #[test]
    fn the_drop_cap_stays_put_while_the_first_words_are_typed() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Chapter One");
        let ctx = h.ctx.clone();
        h.app.set_para(&ctx, |p| p.set_chapter_title(true));
        h.key(Key::Enter, Modifiers::NONE);
        h.app.set_para(&ctx, |p| (p.align, p.spacing) = (model::Align::Justify, 1.15));
        let setup = model::PageSetup { drop_cap_lines: 3, ..h.app.doc.setup.clone() };
        h.app.set_setup(&ctx, setup);
        // Where the cap's ink is on the page.
        let ink = |h: &Harness| {
            let l = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
            l.paras.iter().find(|p| p.cap).map(|p| p.galley.mesh_bounds.translate(egui::vec2(p.x, p.y)))
        };
        h.type_text("I");
        let alone = ink(&h).expect("a cap once the letter is typed");
        for more in ["t", " was"] {
            h.type_text(more);
            let now = ink(&h).unwrap();
            assert!((now.min.y - alone.min.y).abs() < 0.01 && (now.max.y - alone.max.y).abs() < 0.01, "after {more:?}: {alone:?} then {now:?}");
        }
    }

    #[test]
    fn enter_beside_a_drop_cap_goes_on_to_the_next_line_beside_it() {
        let mut h = Harness::new();
        short_paragraph_beside_a_cap(&mut h);
        let ctx = h.ctx.clone();
        let line_top = |h: &Harness| h.app.doc.layout_page(&ctx, 0, 1.0, &[]).caret_rect(h.app.caret, h.app.prefer_next).top();
        let first = line_top(&h);
        h.key(Key::Enter, Modifiers::NONE);
        let second = line_top(&h);
        h.type_text("The telephone rang.");
        h.key(Key::Enter, Modifiers::NONE);
        let third = line_top(&h);
        h.type_text("He let it ring.");

        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let cap = layout.paras.iter().find(|p| p.cap).unwrap();
        let pitch = second - first;
        assert!(pitch > 5.0 && pitch < 30.0, "the next line, not below the cap: {first} then {second}");
        assert!((third - second - pitch).abs() < 1.0, "and the one after: {third}");
        for words in ["The telephone rang.", "He let it ring."] {
            let at = h.app.doc.visible_text().find(words).unwrap();
            let p = layout.paras.iter().find(|p| p.start <= at && at < p.end).unwrap();
            assert!(p.beside && p.x > 10.0 && p.y < cap.y + cap.height, "{words:?} beside the cap");
        }

        // Clicking there finds them, and pagination from scratch agrees.
        let hit = layout.hit(egui::vec2(layout.paras.iter().find(|p| p.beside).unwrap().x + 20.0, third + 2.0));
        let he = h.app.doc.visible_text().find("He let").unwrap();
        assert!((he..=he + 15).contains(&hit), "a click on the third line beside the cap is in its paragraph: {hit}");
        let spans = h.app.doc.spans.clone();
        h.app.doc.full_paginate(&ctx, &h.app.typing.clone());
        assert_eq!(h.app.doc.spans, spans);
    }

    #[test]
    fn a_tab_typed_beside_a_drop_cap_moves_the_caret_at_once() {
        let mut h = Harness::new();
        short_paragraph_beside_a_cap(&mut h);
        let ctx = h.ctx.clone();
        // Justified, like a novel: egui leaves out the whitespace at a row's ends (`justified_edges`).
        h.app.set_para(&ctx, |p| p.align = model::Align::Justify);
        let caret_x = |h: &Harness| h.app.doc.layout_page(&ctx, 0, 1.0, &[]).caret_rect(h.app.caret, h.app.prefer_next).left();
        let before = caret_x(&h);
        h.key(Key::Tab, Modifiers::NONE);
        let after = caret_x(&h);
        assert!(h.app.doc.visible_text().ends_with('\t'), "a tab was typed");
        assert!(after > before + 5.0, "the caret is after the tab: {before} then {after}");
        h.type_text("x");
        let x_at = caret_x(&h);
        assert!(x_at > after, "and the x after that: {after} then {x_at}");
        assert!(h.app.doc.visible_text().ends_with("\tx"), "the keyboard stayed on the page");
    }

    #[test]
    fn the_contents_pages_go_before_the_story_and_hold_none_of_its_text() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Chapter One");
        let ctx = h.ctx.clone();
        h.app.set_para(&ctx, |p| p.set_chapter_title(true));
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("It was dark.");
        h.app.set_caret(&ctx, 3, false);
        h.app.set_contents(&ctx, true);
        assert_eq!(h.app.doc.flow.text, "Chapter One\nIt was dark.\n", "the text is unchanged");
        assert_eq!((h.app.doc.pages(), h.app.target, h.app.caret), (2, 0, 3), "shown, the caret left where it was");
        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        assert_eq!(layout.paras[0].contents.as_ref().unwrap().links[0].1, 1, "Chapter One is on page 2");

        // Typing while they are shown writes at the caret, and shows it.
        h.type_text("x");
        assert_eq!((h.app.doc.flow.text.as_str(), h.app.target), ("Chaxpter One\nIt was dark.\n", 1));
        // Backspace at the start of the story, or deleting all of it, leaves the contents alone.
        h.app.set_caret(&ctx, 0, false);
        h.key(Key::Backspace, Modifiers::NONE);
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Delete, Modifiers::NONE);
        assert_eq!((h.app.doc.flow.text.as_str(), h.app.doc.pages()), ("\n", 2));
        // Undo is for the text: it all comes back, the contents staying.
        while h.app.doc.flow.text != "Chapter One\nIt was dark.\n" {
            h.key(Key::Z, Modifiers::COMMAND);
        }
        assert!(h.app.doc.setup.contents);
        h.app.set_contents(&ctx, false);
        assert_eq!((h.app.doc.pages(), h.app.target), (1, 0));
    }

    #[test]
    fn a_new_page_slides_in_but_going_back_to_it_slides_out_of_the_pile() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("hello");
        h.key(Key::Enter, Modifiers::COMMAND);
        assert_eq!(h.app.slide_in, Some(1), "the added page slides in");
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!(h.app.slide_in, None);

        h.key(Key::PageUp, Modifiers::NONE);
        h.frames(90, vec![], Modifiers::NONE);
        h.key(Key::PageDown, Modifiers::NONE);
        assert_eq!(h.app.slide_in, None, "a page that was already there comes out of the pile");
    }

    #[test]
    fn the_scrollbar_holds_the_pages_half_out_then_moves_them_together() {
        let mut h = Harness::new();
        h.app.appearance = Appearance::Paperstack;
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..6 {
            h.type_text("page");
            h.key(Key::Enter, Modifiers::COMMAND);
        }
        h.frames(120, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 1);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!((h.app.target, h.app.pos), (1, 1.0));

        // Dragging the thumb right slides the pages half out one by one, following it. The page
        // and the caret stay put meanwhile.
        let (a, b) = h.app.last_track;
        let at = |page: f32| a + (b - a) * page / 6.0;
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        h.frames(1, vec![egui::Event::PointerMoved(at(1.0)), button(at(1.0), true)], Modifiers::NONE);
        h.frames(1, vec![egui::Event::PointerMoved(at(3.5))], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert!(near(h.app.held, 2.5), "{}", h.app.held);
        assert_eq!((h.app.target, h.app.pos, h.app.scrub_page()), (1, 1.0, Some(4)));
        let (rect, ctx) = (h.app.last_page_rect, h.ctx.clone());
        let half = (-rect.width() / 2.0).round();
        assert_eq!(h.app.held_offset(&ctx, rect, 2, 1, 2.0).x.round(), half, "half out");
        assert!(h.app.held_offset(&ctx, rect, 1, 1, 2.0).x < h.app.held_offset(&ctx, rect, 2, 1, 2.0).x, "a sheet apart");
        // Pointing here again lays them back; pointing back slides the page behind half out of the pile.
        h.frames(1, vec![egui::Event::PointerMoved(at(1.0))], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert!(near(h.app.held, 0.0), "{}", h.app.held);
        h.frames(1, vec![egui::Event::PointerMoved(at(0.0))], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert!(near(h.app.held, -1.0), "{}", h.app.held);
        assert_eq!(h.app.held_offset(&ctx, rect, 0, 1, -1.0).x.round(), half);

        // Letting go moves them all together, on from where they were held.
        h.frames(1, vec![egui::Event::PointerMoved(at(6.0))], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        h.frames(1, vec![button(at(6.0), false)], Modifiers::NONE);
        h.frames(1, vec![], Modifiers::NONE);
        let (from, to, _, held) = h.app.batch.unwrap();
        assert!((from, to) == (1, 6) && near(held, 5.0), "{:?}", h.app.batch);
        assert_eq!(h.app.doc.page_of(h.app.caret), 6);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!((h.app.batch, h.app.held, h.app.pos), (None, 0.0, 6.0));

        // Back the same way: half out of the pile while held, then all onto the page together.
        h.frames(1, vec![egui::Event::PointerMoved(at(6.0)), button(at(6.0), true)], Modifiers::NONE);
        h.frames(1, vec![egui::Event::PointerMoved(at(4.5))], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert!(near(h.app.held, -1.5), "{}", h.app.held);
        h.frames(1, vec![button(at(4.5), false)], Modifiers::NONE);
        h.frames(1, vec![], Modifiers::NONE);
        let (from, to, _, held) = h.app.batch.unwrap();
        assert!((from, to) == (6, 4) && near(held, -1.5), "{:?}", h.app.batch);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!((h.app.batch, h.app.held, h.app.pos), (None, 0.0, 4.0));
    }

    #[test]
    fn in_the_paperstack_the_thumb_let_go_stays_where_it_was_let_go() {
        let mut h = Harness::new();
        h.app.appearance = Appearance::Paperstack;
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..6 {
            h.type_text("page");
            h.key(Key::Enter, Modifiers::COMMAND);
        }
        h.frames(120, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 1);
        h.frames(60, vec![], Modifiers::NONE);
        let (a, b) = h.app.last_track;
        let at = |page: f32| a + (b - a) * page / 6.0;
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.frames(1, vec![egui::Event::PointerMoved(at(1.0)), button(at(1.0), true)], Modifiers::NONE);
        h.frames(1, vec![egui::Event::PointerMoved(at(5.0))], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        let held = thumb(&h).unwrap().center().x;
        assert!((held - at(5.0).x).abs() < 2.0, "the thumb follows the pointer");
        // Let go, and every frame after: never back where the drag began, even for one frame.
        h.frames(1, vec![button(at(5.0), false)], Modifiers::NONE);
        for frame in 0..40 {
            let x = thumb(&h).unwrap().center().x;
            assert!((x - held).abs() < 2.0, "frame {frame} after letting go: the thumb at {x}, let go at {held}");
            h.frames(1, vec![], Modifiers::NONE);
        }
        assert_eq!(h.app.target, 5);
    }

    #[test]
    fn in_a_book_the_scrollbar_turns_the_pages_along_with_it() {
        let mut h = Harness::new();
        assert_eq!(h.app.appearance, Appearance::Book, "a book is the default");
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..6 {
            h.type_text("page");
            h.key(Key::Enter, Modifiers::COMMAND);
        }
        h.frames(120, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 1);
        h.frames(150, vec![], Modifiers::NONE);
        assert_eq!(h.app.pos, 1.0);

        // The pages turn with the thumb, nothing is held out, and the caret goes along.
        let (a, b) = h.app.last_track;
        let at = |page: f32| a + (b - a) * page / 6.0;
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.frames(1, vec![egui::Event::PointerMoved(at(1.0)), button(at(1.0), true)], Modifiers::NONE);
        h.frames(1, vec![egui::Event::PointerMoved(at(3.4))], Modifiers::NONE);
        h.frames(10, vec![], Modifiers::NONE);
        assert!((h.app.pos - 3.4).abs() < 0.01, "{}", h.app.pos);
        assert_eq!((h.app.target, h.app.held), (3, 0.0));
        // Let go, the page turning finishes by itself, without moving pages together.
        h.frames(1, vec![button(at(3.4), false)], Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!((h.app.pos, h.app.target, h.app.batch), (3.0, 3, None));

        // Going to a post-it turns page by page too.
        let start = h.app.doc.spans[0].start;
        h.app.doc.notes.push(model::Note { id: 7, start, end: start + 2, text: String::new(), color: 0 });
        h.app.go_to_note(&ctx, 7);
        h.frames(1, vec![], Modifiers::NONE);
        assert_eq!((h.app.target, h.app.batch), (0, None));
        assert!(h.app.pos > 0.0 && h.app.pos < 3.0, "{}", h.app.pos);
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!(h.app.pos, 0.0);
    }

    #[test]
    fn a_backspaced_page_slides_out() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("hello");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(90, vec![], Modifiers::NONE);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 1);
        assert!(h.app.slide_out.is_some(), "the page slides out");
        assert_eq!(h.app.pos, 0.0, "without going back through the page before");
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.slide_out, None);
    }

    #[test]
    fn pages_added_quickly_all_slide_in() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("hello");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.key(Key::Enter, Modifiers::COMMAND);
        h.key(Key::Enter, Modifiers::COMMAND);
        assert_eq!(h.app.target, 3);
        assert_eq!(h.app.slide_in, Some(1), "it keeps sliding, and so do the ones after it");
        h.frames(120, vec![], Modifiers::NONE);
        assert_eq!(h.app.slide_in, None);
    }

    #[test]
    fn swiping_sideways_with_two_fingers_moves_through_pages() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("one");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.type_text("two");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(90, vec![], Modifiers::NONE);
        h.key(Key::Home, Modifiers::COMMAND);
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 0);

        let over_page = egui::Event::PointerMoved(h.app.last_page_rect.center());
        let swipe = |dx: f32| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(dx, 0.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        };
        h.frames(1, vec![over_page], Modifiers::NONE);
        // Fingers to the left: forward, one page per swipe length.
        for _ in 0..2 {
            h.frames(1, vec![swipe(-40.0)], Modifiers::NONE);
        }
        h.frames(20, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 1);
        assert_eq!(h.app.doc.page_of(h.app.caret), 0, "the caret stays where it was");
        // A pause, then fingers to the right: back again.
        h.frames(30, vec![], Modifiers::NONE);
        for _ in 0..2 {
            h.frames(1, vec![swipe(40.0)], Modifiers::NONE);
        }
        h.frames(20, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 0);
    }

    #[test]
    fn typing_new_pages_and_backspacing_them_away() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("hello");
        assert_eq!(h.app.doc.visible_text(), "hello");

        // Add two empty pages, then remove them again with backspace.
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 2);
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 3);
        assert_eq!(h.app.target, 2);
        assert_eq!(h.app.slide_in, None, "the new page has slid in and settled");

        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 2);
        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 1);
        assert_eq!(h.app.doc.visible_text(), "hello", "backspacing a page must not eat text");
        assert_eq!(h.app.target, 0);
    }

    #[test]
    fn typing_past_the_page_end_flows_onto_a_new_page() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..80 {
            h.type_text("a line of text\n");
        }
        h.frames(90, vec![], Modifiers::NONE);
        assert!(h.app.doc.pages() >= 2, "pages: {}", h.app.doc.pages());
        assert_eq!(h.app.target, h.app.doc.pages() - 1, "cursor should follow the text");
        assert_eq!(h.app.doc.flow.text.matches("a line of text").count(), 80);
    }

    #[test]
    fn changing_margins_and_orientation_reflows() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..150 {
            h.type_text("a line of text\n");
        }
        h.frames(60, vec![], Modifiers::NONE);
        let before = h.app.doc.pages();
        let mut setup = h.app.doc.setup.clone();
        setup.margin_top = 160.0;
        setup.margin_bottom = 160.0;
        h.app.set_setup(&h.ctx.clone(), setup);
        h.frames(90, vec![], Modifiers::NONE);
        assert!(h.app.doc.pages() > before);
        let mut setup = h.app.doc.setup.clone();
        setup.margin_top = 72.0;
        setup.margin_bottom = 72.0;
        h.app.set_setup(&h.ctx.clone(), setup);
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), before, "text flows back when margins shrink again");
        assert_eq!(h.app.doc.flow.text.matches("a line of text").count(), 150);
    }

    #[test]
    fn changing_the_paper_keeps_the_page_being_read_in_view() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        for k in 0..150 {
            h.type_text(&format!("line {k} of the story\n"));
        }
        let ctx = h.ctx.clone();
        h.app.turn_to(&ctx, 2, false);
        assert_eq!(h.shown(), 2);
        let first = h.app.doc.spans[2].start;
        let caret = h.app.caret;
        h.click_widget("Page");
        h.click_widget("Letter");
        assert_eq!(h.app.doc.setup.paper_h, 792.0);
        let shown = h.shown();
        assert_eq!(shown, h.app.doc.page_of(first), "the text read before is still shown, not the caret's last page");
        assert_eq!(h.app.caret, caret, "the caret stays where it was");
    }

    #[test]
    fn undo_and_redo_work_on_typed_text() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("hello");
        h.type_text(" world");
        assert_eq!(h.app.doc.visible_text(), "hello world");
        h.key(Key::Z, Modifiers::COMMAND);
        h.frames(5, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.visible_text(), "", "typing within a second undoes as one step");
        h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        h.frames(5, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.visible_text(), "hello world");
        // The caret is back at the end, so typing continues there.
        h.type_text("!");
        assert_eq!(h.app.doc.visible_text(), "hello world!");
    }

    #[test]
    fn search_finds_matches_and_flips_to_their_page() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..90 {
            h.type_text("some filler text\n");
        }
        h.type_text("the NEEDLE is here");
        h.frames(90, vec![], Modifiers::NONE);
        assert!(h.app.doc.pages() >= 2);
        // Go back to the first page, then search.
        h.app.target = 0;
        h.frames(120, vec![], Modifiers::NONE);
        assert_eq!(h.app.pos.round() as usize, 0);
        h.app.open_search();
        h.app.search.query = "needle".into();
        h.frames(120, vec![], Modifiers::NONE);
        assert_eq!(h.app.search.matches.len(), 1);
        assert_eq!(h.app.target, h.app.doc.pages() - 1, "moved to the page with the match");
        assert_eq!(h.app.pos.round() as usize, h.app.doc.pages() - 1);
    }

    #[test]
    fn the_search_field_is_as_tall_as_its_buttons_which_stay_put_and_close_it() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("a needle in a haystack");
        h.app.open_search();
        h.frames(3, vec![], Modifiers::NONE);
        let field = h.widget_rect("Find in document").expect("the field shows");
        let close = h.widget_rect("Close (Esc)").expect("a close button");
        let next = h.widget_rect("Next (Enter)").expect("a next button");
        assert_eq!(field.height(), close.height(), "field {field:?}, button {close:?}");
        assert!((field.center().y - close.center().y).abs() < 0.5, "on one line: {field:?} {close:?}");
        assert!(field.right() < next.left() - 40.0, "room for the count between them: {field:?} {next:?}");

        h.type_text("needle");
        assert_eq!(h.app.search.matches.len(), 1);
        assert_eq!(h.widget_rect("Close (Esc)"), Some(close), "the count does not push the buttons");
        assert_eq!(h.widget_rect("Find in document"), Some(field));

        h.click_widget("Close (Esc)");
        assert!(!h.app.search.open);
        assert!(h.widget_rect("Find in document").is_none());
    }

    /// Where the document's name was last painted (each copy of it), and the room it was clipped to.
    fn painted_name(h: &Harness) -> (Vec<egui::Rect>, egui::Rect) {
        let name = h.app.doc_name();
        let shown: Vec<_> = h.painted.iter().filter_map(|cs| {
            let egui::Shape::Text(t) = &cs.shape else { return None };
            (t.galley.job.text == name).then(|| (t.visual_bounding_rect(), cs.clip_rect))
        }).collect();
        assert!(!shown.is_empty(), "the name {name:?} is shown");
        (shown.iter().map(|s| s.0).collect(), shown[0].1)
    }

    #[test]
    fn the_file_name_is_always_in_the_toolbar_and_runs_past_when_there_is_little_room() {
        let mut h = Harness::new();
        h.app.path = Some(std::path::PathBuf::from("/tmp/Hatch.caprice"));
        h.width = 1400.0;
        h.frames(3, vec![], Modifiers::NONE);
        let file = h.widget_rect("File").unwrap();
        assert_eq!(h.app.doc_name(), "Hatch", "without the file's ending");
        let (at, room) = painted_name(&h);
        assert_eq!(at.len(), 1, "with room, the whole name, still");
        assert!(room.contains_rect(at[0]) && at[0].left() > file.right(), "{at:?} in {room:?}");
        assert!(h.widget_rect("More tools").is_none(), "no ⋯ when everything fits");

        // In a narrow window some tools go into "⋯", and the name keeps a few letters' room after it.
        h.width = 700.0;
        h.app.path = Some(std::path::PathBuf::from("/tmp/The Lion Boy and the Hatch, second draft.caprice"));
        h.frames(3, vec![], Modifiers::NONE);
        let more = h.widget_rect("More tools").expect("a ⋯ button");
        let (at, room) = painted_name(&h);
        assert!(room.width() > 20.0, "at least about four letters: {room:?}");
        assert!(room.left() > more.right() && at[0].width() > room.width(), "too little for all of it: {at:?} {room:?}");

        // It moves along, and comes round again without a gap in which nothing shows.
        let mut lefts = Vec::new();
        for _ in 0..30 {
            h.time += 1.0; // a second later
            h.frames(1, vec![], Modifiers::NONE);
            let (at, now) = painted_name(&h);
            assert_eq!(now, room, "the room stays put");
            assert!(at.iter().any(|r| r.intersects(room)), "some of the name shows: {at:?}");
            lefts.push(at[0].left());
        }
        assert!(lefts.windows(2).any(|w| w[1] < w[0]) && lefts.windows(2).any(|w| w[1] > w[0]), "moves, and starts over: {lefts:?}");
        let rests = |w: &[f32]| w[0] == w[1] && (w[0] - room.left()).abs() < 1.0;
        assert!(lefts.windows(2).any(rests), "between passes it rests, its start showing: {lefts:?}");

        // Opening the second row leaves the name where it is.
        h.click_widget("More tools");
        assert!(h.app.more_tools);
        assert_eq!(painted_name(&h).1, room);
    }

    #[test]
    fn a_long_message_is_shown_whole_in_a_narrow_window_and_stays_long_enough_to_read() {
        let mut h = Harness::new();
        h.width = 700.0;
        h.frames(3, vec![], Modifiers::NONE);
        let said = "Caprice's server has used up what its host, Cloudflare, allows it in a day. Stories online are off \
            until midnight UTC, in about 6 hours. What you write stays safe in this browser.";
        h.app.status = format!("- {said}");
        h.frames(2, vec![], Modifiers::NONE);
        let shown = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == said => Some(t.visual_bounding_rect()),
            _ => None,
        });
        let shown = shown.expect("the message is shown");
        assert!(shown.left() >= 0.0 && shown.right() <= h.width, "it fits the window: {shown:?}");
        assert!(shown.height() > 20.0, "on more than one line: {shown:?}");
        h.time += 6.0;
        h.frames(1, vec![], Modifiers::NONE);
        assert!(painted_texts(&h).iter().any(|t| t == said), "still there after 6 seconds");
    }

    #[test]
    fn tools_that_do_not_fit_open_in_a_second_row_under_the_toolbar() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Plain words and red words.");
        assert!(h.widget_rect("More tools").is_none() && h.widget_rect("Scene").is_some(), "all fit in the usual window");

        h.width = 520.0;
        h.frames(3, vec![], Modifiers::NONE);
        let file = h.widget_rect("File").expect("the first tools stay");
        let more = h.widget_rect("More tools").expect("a ⋯ button");
        assert!(more.left() > file.right());
        assert!(h.widget_rect("Scene").is_none() && h.widget_rect("Text colour").is_none(), "the last tools are put away");

        h.click_widget("More tools");
        let scene = h.widget_rect("Scene").expect("in the second row");
        let colour = h.widget_rect("Text colour").expect("in the second row");
        assert!(scene.top() > more.bottom() && colour.top() > more.bottom(), "under the toolbar: {scene:?} {colour:?}");

        // A menu opened from the row works, and the row stays open.
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 16, false);
        h.app.set_caret(&ctx, 19, true);
        h.click_widget("Text colour");
        h.click_widget("Red");
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(painted_look(&h, "red"), Some((false, egui::Color32::from_rgb(205, 40, 40))));
        assert!(h.app.more_tools);

        // A click on the page closes the row.
        h.click_in_page(egui::vec2(10.0, 300.0));
        assert!(!h.app.more_tools);
        assert!(h.widget_rect("Scene").is_none());

        // Wider, the row lies over the top of the page. A click between its tools stays on it.
        h.width = 760.0;
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("More tools");
        let scene = h.widget_rect("Scene").expect("still put away");
        // With a small top margin, so the row covers the first line of text.
        let ctx = h.ctx.clone();
        let mut setup = h.app.doc.setup.clone();
        setup.margin_top = 12.0;
        h.app.set_setup(&ctx, setup);
        h.app.set_caret(&ctx, 0, false);
        h.frames(2, vec![], Modifiers::NONE);
        let caret = h.app.caret;
        let note = h.widget_rect("Note").expect("put away too");
        assert!(note.top() > h.widget_rect("More tools").unwrap().bottom());
        let gap = egui::pos2(note.left() - 5.0, note.center().y);
        assert!(h.app.last_page_rect.contains(gap), "over the page: {gap:?} {:?}", h.app.last_page_rect);
        h.press_at(gap, true);
        h.press_at(gap, false);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.caret, caret, "the click did not reach the page");
        assert!(h.app.more_tools);

        // Find opens the search bar under the row, not over it.
        h.app.open_search();
        h.frames(2, vec![], Modifiers::NONE);
        let field = h.widget_rect("Find in document").expect("the search bar");
        assert!(field.top() > scene.bottom(), "{field:?} under {scene:?}");
    }

    #[test]
    fn in_a_narrow_window_the_docks_hold_their_buttons_without_overlap() {
        let mut h = Harness::new();
        // A tiling window manager makes the window as narrow as it likes, whatever its smallest size.
        for width in [1200.0, 560.0, 450.0, 390.0, 360.0, ui::MIN_WINDOW[0], 300.0, 250.0, 200.0, 150.0, 100.0, 40.0] {
            h.width = width;
            h.frames(3, vec![], Modifiers::NONE);
            let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 900.0));
            let (top, bottom) = (App::dock_rect(window, true), App::dock_rect(window, false));

            // Each button and each word in a dock is inside it, clear of the others.
            let new_page = h.widget_rect("+ New page").or_else(|| h.widget_rect("+"));
            let mut parts: Vec<_> = [new_page, h.widget_rect("Fit"), h.widget_rect("Scratchpad")].into_iter().flatten().collect();
            let words: Vec<_> = h.painted.iter().filter_map(|cs| {
                let egui::Shape::Text(t) = &cs.shape else { return None };
                let at = t.visual_bounding_rect();
                (at.center().y > bottom.top() - 20.0 && !parts.iter().any(|b| b.contains(at.center()))).then_some(at)
            }).collect();
            parts.extend(words);
            let top_parts: Vec<_> = [h.widget_rect("File"), h.widget_rect("More tools")].into_iter().flatten().collect();
            for (dock, parts) in [(bottom, &parts), (top, &top_parts)] {
                for (i, a) in parts.iter().enumerate() {
                    assert!(dock.contains_rect(*a), "at {width}: {a:?} is outside its dock {dock:?}");
                    for b in &parts[i + 1..] {
                        assert!(!a.intersects(*b), "at {width}: {a:?} over {b:?}");
                    }
                }
            }
            if width >= ui::MIN_WINDOW[0] {
                assert!(h.widget_rect("Scratchpad").is_some() && h.widget_rect("File").is_some(), "at {width}");
                assert!(parts.len() >= 4, "at {width}: the zoom at least, beside the buttons");
            }
            if width == 340.0 {
                assert!(h.widget_rect("+ New page").is_none() && h.widget_rect("+").is_some(), "short for its name");
            }
        }
        // Too narrow, the Scratchpad goes before New page and Fit.
        h.width = 200.0;
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.widget_rect("Scratchpad").is_none() && h.widget_rect("Fit").is_some() && h.widget_rect("+").is_some());
    }

    #[test]
    fn the_toolbar_settles_at_every_width_and_its_second_row_holds_its_tools() {
        let labels = ["File", "Paragraph style", "Page", "Image", "Note", "Find", "Claude", "Scene", "Text colour", "More tools"];
        let tools = |h: &mut Harness| -> Vec<Option<egui::Rect>> {
            h.ctx.enable_accesskit();
            h.frames(1, vec![], Modifiers::NONE);
            let nodes = h.access.as_ref().map_or(&[][..], |t| &t.nodes[..]);
            labels.iter().map(|l| find_widget(nodes, l).map(|r| {
                egui::Rect::from_min_max(egui::pos2(r.x0 as f32, r.y0 as f32), egui::pos2(r.x1 as f32, r.y1 as f32))
            })).collect()
        };
        let mut h = Harness::new();
        for width in (300..=1200).step_by(3).map(|w| w as f32) {
            h.width = width;
            h.app.more_tools = true;
            h.frames(4, vec![], Modifiers::NONE);
            let (before, after) = (tools(&mut h), tools(&mut h));
            assert_eq!(before, after, "at {width} the tools stay put");
            let top = App::dock_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 900.0)), true);
            for (label, at) in labels.iter().zip(&after) {
                assert!(at.is_none_or(|r| r.right() <= top.right() - 13.5), "at {width}, {label} {at:?} sticks out of {top:?}");
            }
        }
    }

    /// Everything that takes clicks in the docks and the second row of tools, by name, as last drawn.
    fn dock_widgets(h: &mut Harness) -> Vec<(String, egui::Rect)> {
        use egui::accesskit::Role;
        h.ctx.enable_accesskit();
        h.frames(1, vec![], Modifiers::NONE);
        let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(h.width, 900.0));
        let bottom = App::dock_rect(window, false);
        let nodes = h.access.as_ref().map_or(&[][..], |t| &t.nodes[..]);
        let all: Vec<_> = nodes.iter().filter(|(_, n)| !matches!(n.role(), Role::Label | Role::Window | Role::GenericContainer)).filter_map(|(_, n)| {
            let b = n.bounds()?;
            let r = egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
            let in_docks = r.center().y < h.app.tools_bottom || r.center().y > bottom.top();
            in_docks.then(|| (n.label().unwrap_or_default().to_string(), r))
        }).collect();
        // Not the second row's own ground, which takes clicks only so the page under it does not.
        all.iter().filter(|(_, r)| !all.iter().any(|(_, o)| o != r && r.contains_rect(*o))).cloned().collect()
    }

    #[test]
    fn at_any_width_the_docks_settle_and_hold_their_tools_apart() {
        let mut h = Harness::new();
        for name in ["/tmp/Hatch.caprice", "/tmp/The Lion Boy and the Hatch, second draft, with all the notes.caprice"] {
            h.app.path = Some(std::path::PathBuf::from(name));
            for width in (40..=1300).step_by(3).map(|w| w as f32) {
                h.width = width;
                h.app.more_tools = true;
                h.frames(4, vec![], Modifiers::NONE);
                let (before, after) = (dock_widgets(&mut h), dock_widgets(&mut h));
                assert_eq!(before, after, "at {width} the docks settle, nothing moves from frame to frame");
                let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 900.0));
                let (top, bottom) = (App::dock_rect(window, true), App::dock_rect(window, false));
                // The second row of tools reaches down to `tools_bottom`, and across the window at most.
                let second = Rect::from_min_max(egui::pos2(8.0, top.bottom()), egui::pos2(width - 8.0, h.app.tools_bottom));
                for (i, (label, at)) in after.iter().enumerate() {
                    let dock = if at.center().y > bottom.top() { bottom } else if at.center().y < top.bottom() { top } else { second };
                    assert!(dock.shrink(4.0).contains_rect(*at), "at {width}, {label:?} {at:?} sticks out of {dock:?}");
                    for (other, b) in &after[i + 1..] {
                        assert!(!at.intersects(*b), "at {width}, {label:?} {at:?} is over {other:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_page_bar_leaves_no_empty_room_left_of_its_buttons() {
        let mut h = Harness::new();
        for width in (340..=1200).step_by(10).map(|w| w as f32) {
            h.width = width;
            h.frames(3, vec![], Modifiers::NONE);
            let bottom = App::dock_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 900.0)), false);
            // The page count, the track or a button: whatever is leftmost in the bar.
            let left = h.painted.iter().filter_map(|cs| {
                let at = match &cs.shape {
                    egui::Shape::Text(t) => t.visual_bounding_rect(),
                    egui::Shape::Rect(r) => r.rect,
                    _ => return None,
                };
                (bottom.contains(at.center()) && at.width() < bottom.width() - 20.0).then_some(at.left())
            }).fold(f32::INFINITY, f32::min);
            assert!(left - bottom.left() < 18.0 + 80.0, "at {width} the bar starts at {left}, its dock at {}", bottom.left());
        }
    }

    #[test]
    fn on_a_phone_the_toolbar_holds_file_undo_and_redo_with_the_name_in_the_middle_and_the_rest_under_more() {
        let mut h = Harness::new();
        h.app.path = Some(std::path::PathBuf::from("/tmp/Hatch.caprice"));
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.widget_rect("Undo").is_none() && h.widget_rect("More tools").is_none(), "on a desktop, every tool and no arrows");

        (h.width, h.height) = (390.0, 800.0);
        h.frames(3, vec![], Modifiers::NONE);
        let top = App::dock_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(390.0, 800.0)), true);
        let [file, undo, redo, more] = ["File", "Undo", "Redo", "More tools"].map(|n| h.widget_rect(n).unwrap_or_else(|| panic!("{n} in the toolbar")));
        assert!(file.right() < undo.left() && undo.right() < redo.left(), "{file:?} {undo:?} {redo:?}");
        assert!(top.right() - more.right() < 20.0, "⋯ at the right end: {more:?} in {top:?}");
        let (at, _) = painted_name(&h);
        assert_eq!(at.len(), 1, "the whole name");
        assert!(at[0].left() > redo.right() && at[0].right() < more.left(), "between them: {at:?}");
        assert!((at[0].center().x - top.center().x).abs() < 2.0, "in the middle of the dock: {at:?}");

        // Everything else is under "⋯", which opens under the toolbar.
        assert!(h.widget_rect("Paragraph style").is_none() && h.widget_rect("Scene").is_none());
        h.click_widget("More tools");
        for name in ["Paragraph style", "Page", "Insert", "Note", "Find", "Scene", "Text colour"] {
            let at = h.widget_rect(name).unwrap_or_else(|| panic!("{name} under ⋯"));
            assert!(at.top() > top.bottom(), "{name} {at:?}");
        }
        h.app.more_tools = false;

        // The arrows undo and redo, there being no keys for them.
        h.type_text("Hello");
        h.time += 5.0;
        h.type_text(" there");
        h.click_widget("Undo");
        assert_eq!(h.text(), "Hello");
        h.click_widget("Undo");
        assert_eq!(h.text(), "");
        h.click_widget("Redo");
        assert_eq!(h.text(), "Hello");
    }

    #[test]
    fn on_a_phone_the_page_bar_holds_the_count_the_track_and_small_buttons_with_no_room_left_empty() {
        let mut h = Harness::new();
        (h.width, h.height) = (390.0, 800.0);
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("+");
        h.click_widget("+");
        h.frames(90, vec![], Modifiers::NONE);
        let bottom = App::dock_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(390.0, 800.0)), false);
        let [new, fit, pad] = ["+", "Fit", "Scratchpad"].map(|n| h.widget_rect(n).unwrap_or_else(|| panic!("{n} in the page bar")));
        assert!(new.right() < fit.left() && fit.right() < pad.left(), "{new:?} {fit:?} {pad:?}");
        assert!(pad.width() <= 30.0, "the scratchpad as a pad, not its name");
        assert!(bottom.right() - pad.right() < 24.0, "at the bar's end: {pad:?} {bottom:?}");
        let count = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "3 / 3" => Some(t.visual_bounding_rect()),
            _ => None,
        });
        let count = count.expect("the page count, short");
        assert!(count.left() - bottom.left() < 30.0, "at the bar's start: {count:?}");
        // The track takes the room between, and turns the pages.
        let (a, b) = h.app.last_track;
        assert!(a.x > count.right() && b.x < new.left() && b.x - a.x > 60.0, "{a:?} {b:?}");
        h.scrub_to(0, 3);
        assert_eq!(h.shown(), 0);
        assert!(!painted_texts(&h).iter().any(|t| t.ends_with('%')), "no zoom: two fingers set it");

        // Narrower, the track goes, and what is left stands in the middle.
        h.width = 250.0;
        h.frames(3, vec![], Modifiers::NONE);
        let bottom = App::dock_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(250.0, 800.0)), false);
        let [new, pad] = ["+", "Scratchpad"].map(|n| h.widget_rect(n).unwrap_or_else(|| panic!("{n} in the page bar")));
        let count = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "1 / 3" => Some(t.visual_bounding_rect()),
            _ => None,
        });
        let (left, right) = (count.map_or(new.left(), |c| c.left()), pad.right());
        assert!(((left - bottom.left()) - (bottom.right() - right)).abs() < 12.0, "{left} and {right} in {bottom:?}");
    }

    #[test]
    fn on_a_phone_while_writing_the_page_bar_holds_the_formatting_over_the_keyboard() {
        let mut h = Harness::new();
        (h.width, h.height) = (390.0, 780.0);
        let touch = |id: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None };
        let desk = egui::pos2(4.0, 300.0);
        h.frames(1, vec![touch(1, egui::TouchPhase::Start, desk)], Modifiers::NONE);
        h.frames(30, vec![touch(1, egui::TouchPhase::End, desk)], Modifiers::NONE);
        assert!(h.widget_rect("Fit").is_some() && h.widget_rect("B").is_none(), "not writing: the page bar");

        // A tap on the page brings the keyboard, and the window is shorter by it.
        h.click_in_page(egui::vec2(10.0, 10.0));
        h.height = 460.0;
        h.frames(5, vec![], Modifiers::NONE);
        let bottom = App::dock_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(390.0, 460.0)), false);
        assert!(h.widget_rect("Fit").is_none() && h.widget_rect("+").is_none());
        for name in ["B", "I", "U", "Paragraph style"] {
            let at = h.widget_rect(name).unwrap_or_else(|| panic!("{name} over the keyboard"));
            assert!(bottom.shrink(4.0).contains_rect(at), "{name} {at:?} in {bottom:?}");
        }
        // On a usual phone, 360 points wide, they all fit too.
        h.width = 360.0;
        h.frames(5, vec![], Modifiers::NONE);
        let narrow = App::dock_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(360.0, 460.0)), false);
        let (b, style_btn) = (h.widget_rect("B").unwrap(), h.widget_rect("Paragraph style").unwrap());
        assert!(narrow.shrink(4.0).contains_rect(b.union(style_btn)), "{b:?} to {style_btn:?} in {narrow:?}");
        h.width = 390.0;

        // Bold, and a chapter title, while the keyboard stays up.
        h.click_widget("B");
        h.type_text("Night");
        assert!((0..5).all(|c| h.app.doc.flow.styles[c].bold), "written in bold");
        h.pick_style("Chapter");
        assert!(h.app.doc.para_attrs_at(h.app.caret).is_chapter_title());
        assert!(h.ime.last() == Some(&true), "the keyboard is still up");

        // Put away, it takes the formatting with it.
        h.height = 780.0;
        h.frames(5, vec![], Modifiers::NONE);
        assert!(h.widget_rect("Fit").is_some() && h.widget_rect("B").is_none());
    }

    #[test]
    fn on_a_phone_on_its_side_the_page_fills_the_width_and_the_docks_go_away_while_writing() {
        let mut h = Harness::new();
        // A phone's screen on its side, less the browser's own bars.
        (h.width, h.height, h.monitor) = (830.0, 340.0, Some(egui::vec2(915.0, 412.0)));
        let touch = |id: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None };
        let desk = egui::pos2(4.0, 200.0);
        h.frames(1, vec![touch(1, egui::TouchPhase::Start, desk)], Modifiers::NONE);
        h.frames(30, vec![touch(1, egui::TouchPhase::End, desk)], Modifiers::NONE);
        // A phone's docks, and the page across the window, its top in sight, not a third of it.
        assert!(h.widget_rect("More tools").is_some() && h.widget_rect("B").is_none(), "the phone's toolbar");
        assert!(h.widget_rect("Fit").is_some() && h.widget_rect("Show the tools").is_none());
        let page = h.app.last_page_rect;
        assert!((page.width() - h.app.doc.setup.size().x * view::SIDEWAYS_MOST).abs() < 1.0, "{page:?}");
        assert!(page.top() > 0.0 && page.top() < ui::RESERVED + 10.0 && page.bottom() > 340.0, "{page:?}");

        // A tap on the page brings the keyboard, which leaves a strip: the docks go away for the text.
        h.click_in_page(egui::vec2(10.0, 10.0));
        h.height = 150.0;
        h.frames(5, vec![], Modifiers::NONE);
        for name in ["More tools", "Fit", "B", "+"] {
            assert!(h.widget_rect(name).is_none(), "{name} is away");
        }
        let button = h.widget_rect("Show the tools").expect("the round button");
        assert!(button.left() < 20.0 && button.top() < 20.0, "at the top left: {button:?}");
        h.type_text("It was a dark and stormy night; the rain fell in torrents. ".repeat(12).trim_end());
        let (_, _, caret) = h.app.caret_seen.expect("the caret drawn");
        let y = h.app.last_page_rect.top() + caret.center().y * h.app.zoom;
        assert!(y > 20.0 && y < 130.0, "the caret is in sight above the keyboard at {y}");
        let (written, caret) = (h.app.doc.flow.text.clone(), h.app.caret);
        assert!(h.ime.last() == Some(&true));

        // The button puts the keyboard away, and the docks are back as it goes; the text is as it was.
        h.tap_widget("Show the tools");
        assert!(h.ime.last() == Some(&false), "the keyboard is put away");
        h.height = 340.0;
        h.frames(5, vec![], Modifiers::NONE);
        assert!(h.widget_rect("More tools").is_some() && h.widget_rect("Fit").is_some());
        assert!(h.widget_rect("Show the tools").is_none());
        assert_eq!((h.app.doc.flow.text.as_str(), h.app.caret), (written.as_str(), caret));

        // A tap on the page brings the keyboard back, and puts them away again.
        h.click_in_page(egui::vec2(10.0, 10.0));
        h.height = 150.0;
        h.frames(5, vec![], Modifiers::NONE);
        assert!(h.ime.last() == Some(&true) && h.widget_rect("Fit").is_none() && h.widget_rect("Show the tools").is_some());

        // A tablet's screen is a desk, held either way: its docks stay while the writer writes.
        h.monitor = Some(egui::vec2(1280.0, 800.0));
        h.frames(5, vec![], Modifiers::NONE);
        assert!(h.widget_rect("Show the tools").is_none() && h.widget_rect("B").is_some());
    }

    #[test]
    fn the_page_bar_stands_at_the_side_its_grip_is_dragged_to_and_stays_there() {
        let dir = std::env::temp_dir().join(format!("caprice-bar-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut h = Harness::new();
        h.app.bar = ui::BarPlace::kept_in(Some(dir.join("page_bar.json")));
        for _ in 0..4 {
            h.type_text("page");
            h.key(Key::Enter, Modifiers::COMMAND);
        }
        h.frames(120, vec![], Modifiers::NONE);
        let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(h.width, 900.0));
        let lying = h.app.last_page_rect.center().x;
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let drag = |h: &mut Harness, to: Pos2| {
            let from = h.widget_rect("Move the page bar").expect("the grip").center();
            h.frames(1, vec![egui::Event::PointerMoved(from), button(from, true)], Modifiers::NONE);
            for k in 1..=10 {
                h.frames(1, vec![egui::Event::PointerMoved(from + (to - from) * k as f32 / 10.0)], Modifiers::NONE);
            }
            h.frames(1, vec![button(to, false)], Modifiers::NONE);
            h.frames(60, vec![], Modifiers::NONE);
        };

        // Dragged to the right, the bar stands there: the scratchpad is a pad and New page a "+".
        drag(&mut h, egui::pos2(window.right() - 30.0, 500.0));
        assert_eq!(h.app.bar.side, ui::BarSide::Right);
        let dock = h.app.bar_rect(window, ui::BarSide::Right);
        assert!(h.widget_rect("+ New page").is_none());
        for name in ["Scratchpad", "+", "Fit", "Move the page bar"] {
            let at = h.widget_rect(name).unwrap_or_else(|| panic!("{name} in the bar"));
            assert!(dock.contains_rect(at), "{name} {at:?} is in its dock {dock:?}");
        }
        assert!(h.widget_rect("Scratchpad").unwrap().width() <= 30.0, "an icon, not the name");
        assert!(h.app.last_page_rect.center().x < lying, "the page makes room for the bar");
        assert!(h.app.last_page_rect.right() < dock.left(), "and is clear of it");
        h.click_widget("Scratchpad");
        assert!(h.app.scratchpad_open);

        // Its track runs down: dragging the thumb down goes to a later page.
        assert_eq!(h.app.last_track.0.x, h.app.last_track.1.x);
        h.scrub_to(3, 5);
        assert_eq!(h.shown(), 3);

        // It is kept for next time.
        assert_eq!(ui::BarPlace::kept_in(Some(dir.join("page_bar.json"))).side, ui::BarSide::Right);

        // To the left, then back to the middle, where it lies under the pages again.
        drag(&mut h, egui::pos2(30.0, 500.0));
        assert_eq!(h.app.bar.side, ui::BarSide::Left);
        assert!(h.app.last_page_rect.left() > h.app.bar_rect(window, ui::BarSide::Left).right());
        drag(&mut h, egui::pos2(window.center().x, 850.0));
        assert_eq!(h.app.bar.side, ui::BarSide::Bottom);
        assert!(h.widget_rect("+ New page").is_some() && h.widget_rect("Scratchpad").unwrap().width() > 30.0);
        assert!((h.app.last_page_rect.center().x - lying).abs() < 1.0, "the page back in the middle");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_a_phone_the_page_fills_the_width_scrolls_and_keeps_the_caret_in_sight() {
        let mut h = Harness::new();
        (h.width, h.height) = (412.0, 600.0);
        h.frames(60, vec![], Modifiers::NONE);
        let page = h.app.last_page_rect;
        assert!(page.width() > 412.0 - 24.0 && page.left() >= 0.0 && page.right() <= 412.0, "the width filled: {page:?}");
        assert!((page.top() - (ui::RESERVED + 8.0)).abs() < 1.0, "from its top: {page:?}");
        assert!(h.app.fit, "still fitted");

        // Writing on down the page, the caret stays in sight above the page bar.
        let view_bottom = h.height - ui::RESERVED;
        let caret = |h: &Harness| {
            let page = h.app.last_page_rect;
            let (_, _, r) = h.app.caret_seen.expect("the caret was drawn");
            page.top() + r.bottom() * page.width() / h.app.doc.setup.size().x
        };
        for _ in 0..46 {
            h.type_text("A line.\n");
            h.frames(2, vec![], Modifiers::NONE);
        }
        assert_eq!(h.app.doc.pages(), 1);
        assert!(h.app.last_page_rect.top() < page.top() - 40.0, "the page went up: {:?}", h.app.last_page_rect);
        assert!(caret(&h) <= view_bottom - 20.0, "caret at {} above {view_bottom}", caret(&h));
        assert!(h.app.fit, "and is still as wide");

        // A keyboard coming up makes the window shorter: the caret goes up with it.
        h.height = 420.0;
        h.frames(3, vec![], Modifiers::NONE);
        assert!(caret(&h) <= h.height - ui::RESERVED - 20.0, "caret at {}, the view ends at {}", caret(&h), h.height - ui::RESERVED);

        // Two fingers drag the page down, back towards its top; it stays as wide.
        let was = h.app.last_page_rect;
        let touch = |id: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None };
        let (a, b) = (egui::pos2(150.0, 200.0), egui::pos2(260.0, 200.0));
        // As in a browser, the first finger is the pointer too.
        h.frames(1, vec![egui::Event::PointerMoved(a), touch(1, egui::TouchPhase::Start, a), touch(2, egui::TouchPhase::Start, b)], Modifiers::NONE);
        for k in 1..=10 {
            let d = egui::vec2(0.0, 6.0 * k as f32);
            h.frames(1, vec![touch(1, egui::TouchPhase::Move, a + d), touch(2, egui::TouchPhase::Move, b + d)], Modifiers::NONE);
        }
        h.frames(1, vec![touch(1, egui::TouchPhase::End, a), touch(2, egui::TouchPhase::End, b)], Modifiers::NONE);
        let now = h.app.last_page_rect;
        assert!(now.top() > was.top() + 40.0 && (now.width() - was.width()).abs() < 1.0, "{was:?} → {now:?}");
    }

    #[test]
    fn on_a_phone_the_keyboard_stays_up_while_a_new_page_comes_in_and_a_menu_is_open() {
        let mut h = Harness::new();
        (h.width, h.height) = (412.0, 600.0);
        h.frames(30, vec![], Modifiers::NONE);
        h.type_text("A line.");
        h.frames(5, vec![], Modifiers::NONE);
        assert!(h.ime.last() == Some(&true), "writing, the keyboard is up");

        // "+" brings a new page in, sliding or turning: every frame of it still asks for the keyboard.
        h.ime.clear();
        h.click_widget("+");
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 2);
        assert!(h.ime.iter().all(|&up| up), "the keyboard went down for {} frames of {}", h.ime.iter().filter(|&&up| !up).count(), h.ime.len());

        // Through a menu and a button too.
        h.ime.clear();
        h.click_widget("File");
        h.key(Key::Escape, Modifiers::NONE);
        h.click_widget("Fit");
        h.frames(30, vec![], Modifiers::NONE);
        assert!(h.ime.iter().all(|&up| up), "down for {} frames of {}", h.ime.iter().filter(|&&up| !up).count(), h.ime.len());

        // A field in a window takes the keys, and asks for the keyboard itself.
        h.click_widget("Scratchpad");
        h.click_widget(SCRATCHPAD_HINT);
        h.type_text("a note");
        assert_eq!(h.app.doc.scratchpad, "a note", "typed into the scratchpad, not the story");
        assert!(h.app.ime.is_none() && h.ime.last() == Some(&true), "the field's own keyboard, not the story's");
    }

    #[test]
    fn on_a_touch_screen_the_keyboard_comes_with_a_tap_on_the_page_and_stays_away_once_put_away() {
        let mut h = Harness::new();
        (h.width, h.height) = (412.0, 700.0);
        let touch = |id: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None };
        // A finger on the desk: a touch screen, and no keyboard yet.
        let desk = egui::pos2(4.0, 300.0);
        h.frames(1, vec![touch(1, egui::TouchPhase::Start, desk)], Modifiers::NONE);
        h.frames(30, vec![touch(1, egui::TouchPhase::End, desk)], Modifiers::NONE);
        assert!(h.ime.last() == Some(&false), "no keyboard until the page is tapped");

        // A tap on the page brings it, and it comes up (the window gets shorter).
        h.click_in_page(egui::vec2(100.0, 100.0));
        assert!(h.ime.last() == Some(&true), "a tap on the page asks for the keyboard");
        h.height = 420.0;
        h.frames(5, vec![], Modifiers::NONE);
        h.type_text("A line.");
        assert!(h.ime.last() == Some(&true));

        // Put away, the window is tall again: New page and a pinch no longer bring it back.
        h.height = 700.0;
        h.frames(5, vec![], Modifiers::NONE);
        h.ime.clear();
        h.click_widget("+");
        h.frames(90, vec![], Modifiers::NONE);
        let (a, b) = (egui::pos2(150.0, 300.0), egui::pos2(260.0, 300.0));
        h.frames(1, vec![egui::Event::PointerMoved(a), touch(1, egui::TouchPhase::Start, a), touch(2, egui::TouchPhase::Start, b)], Modifiers::NONE);
        for k in 1..=10 {
            let d = egui::vec2(-3.0 * k as f32, 0.0);
            h.frames(1, vec![touch(1, egui::TouchPhase::Move, a + d), touch(2, egui::TouchPhase::Move, b - d)], Modifiers::NONE);
        }
        h.frames(5, vec![touch(1, egui::TouchPhase::End, a), touch(2, egui::TouchPhase::End, b)], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 2);
        assert!(h.ime.iter().all(|&up| !up), "it came back for {} frames of {}", h.ime.iter().filter(|&&up| up).count(), h.ime.len());

        // Until the page is tapped again.
        h.click_in_page(egui::vec2(100.0, 100.0));
        assert!(h.ime.last() == Some(&true));
    }

    /// A finger put on the screen at `at`, as eframe tells it in a browser: the press first, in a frame
    /// of its own, then the touch with the press again.
    fn finger_down(h: &mut Harness, at: egui::Pos2) {
        let touch = egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase: egui::TouchPhase::Start, pos: at, force: None };
        let press = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        platform::set_pressed_by_finger(true);
        h.frames(1, vec![egui::Event::PointerMoved(at), press.clone()], Modifiers::NONE);
        h.frames(1, vec![press, touch], Modifiers::NONE);
    }

    /// The finger moved to `at`, then lifted there.
    fn finger_to(h: &mut Harness, at: egui::Pos2) {
        let touch = egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase: egui::TouchPhase::Move, pos: at, force: None };
        h.frames(1, vec![touch, egui::Event::PointerMoved(at)], Modifiers::NONE);
    }

    fn finger_up(h: &mut Harness, at: egui::Pos2) {
        let touch = egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase: egui::TouchPhase::End, pos: at, force: None };
        let release = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE };
        h.frames(1, vec![touch, release, egui::Event::PointerGone], Modifiers::NONE);
    }

    /// One finger dragged from `from` by `by`, in ten steps.
    fn swipe(h: &mut Harness, from: egui::Pos2, by: egui::Vec2) {
        finger_down(h, from);
        for k in 1..=10 {
            finger_to(h, from + by * (k as f32 / 10.0));
        }
        finger_up(h, from + by);
        h.frames(60, vec![], Modifiers::NONE);
    }

    /// A story of three pages on a phone, showing the first, with the caret on it.
    fn three_pages_on_a_phone() -> Harness {
        let mut h = Harness::new();
        (h.width, h.height) = (412.0, 700.0);
        h.frames(30, vec![], Modifiers::NONE);
        for _ in 0..2 {
            h.type_text("A line on a page.");
            h.click_widget("+");
            h.frames(90, vec![], Modifiers::NONE);
        }
        h.key(Key::Home, Modifiers::COMMAND);
        h.frames(90, vec![], Modifiers::NONE);
        assert_eq!((h.app.doc.pages(), h.app.target, h.app.caret), (3, 0, 0));
        h.app.writing = None; // the keyboard put away
        h
    }

    /// The scrollbar's thumb as the last frame painted it.
    fn thumb(h: &Harness) -> Option<egui::Rect> {
        h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Rect(r) if r.fill == theme::pal().thumb || r.fill == theme::pal().accent => {
                let (a, b) = h.app.last_track;
                // On the track, as long as it runs.
                let along = egui::Rect::from_two_pos(a, b).expand(r.rect.width().max(r.rect.height()));
                (along.contains(r.rect.center()) && r.rect.width().min(r.rect.height()) == 16.0).then_some(r.rect)
            }
            _ => None,
        })
    }

    #[test]
    fn on_a_touch_screen_a_pinch_zooms_without_turning_a_page_or_selecting_whichever_way_it_goes() {
        let p = egui::pos2;
        // In and out, up and down, sideways, and drifting to one side as far as a swipe that turns a page.
        let ways = [
            ("in, up and down", p(200.0, 300.0), p(210.0, 400.0), p(200.0, 150.0), p(210.0, 560.0)),
            ("out, up and down", p(200.0, 560.0), p(210.0, 150.0), p(200.0, 380.0), p(210.0, 330.0)),
            ("in, sideways", p(150.0, 300.0), p(260.0, 300.0), p(40.0, 300.0), p(370.0, 300.0)),
            ("out, sideways", p(40.0, 300.0), p(370.0, 300.0), p(180.0, 300.0), p(230.0, 300.0)),
            ("in, drifting left", p(200.0, 300.0), p(280.0, 300.0), p(60.0, 300.0), p(240.0, 300.0)),
            // The second finger's press, seen as the first dragging a selection past the text's foot
            // or top, turned the page forward or back.
            ("in, the second finger in the foot margin", p(200.0, 400.0), p(210.0, 632.0), p(200.0, 300.0), p(210.0, 640.0)),
            ("in, the second finger in the top margin", p(200.0, 400.0), p(210.0, 90.0), p(200.0, 500.0), p(210.0, 85.0)),
        ];
        for (way, a, b, a2, b2) in ways {
            let mut h = three_pages_on_a_phone();
            let ctx = h.ctx.clone();
            h.app.go_to_page(&ctx, 1);
            h.frames(90, vec![], Modifiers::NONE);
            let (zoom, caret) = (h.app.zoom, h.app.caret);
            pinch(&mut h, a, b, a2, b2);
            assert!((h.app.zoom - zoom).abs() > 0.2, "{way}: zoomed, {zoom} → {}", h.app.zoom);
            assert_eq!(h.app.target, 1, "{way}: no page turned");
            assert!(!h.app.has_selection() && h.app.writing.is_none(), "{way}: nothing selected, no keyboard");
            assert_eq!(h.app.caret, caret, "{way}: the caret where it was");
        }
    }

    #[test]
    fn on_a_touch_screen_one_finger_swiped_sideways_turns_one_page_and_leaves_the_caret_and_keyboard() {
        let mut h = three_pages_on_a_phone();
        let mid = h.app.last_page_rect.center();
        // To the left goes forward, however far: one page a swipe.
        swipe(&mut h, mid + egui::vec2(100.0, 0.0), egui::vec2(-80.0, 6.0));
        assert_eq!(h.app.target, 1);
        swipe(&mut h, mid + egui::vec2(150.0, 0.0), egui::vec2(-300.0, -10.0));
        assert_eq!(h.app.target, 2);
        // Not past the last page.
        swipe(&mut h, mid + egui::vec2(100.0, 0.0), egui::vec2(-80.0, 0.0));
        assert_eq!(h.app.target, 2);
        // To the right goes back.
        swipe(&mut h, mid - egui::vec2(100.0, 0.0), egui::vec2(80.0, 0.0));
        assert_eq!(h.app.target, 1);
        assert!(!h.app.has_selection() && h.app.caret == 0, "nothing selected, the caret left where it was");
        assert!(h.app.writing.is_none(), "a swipe is no tap: the keyboard stays away");
        // A short one is not a swipe.
        swipe(&mut h, mid, egui::vec2(-30.0, 0.0));
        assert_eq!(h.app.target, 1);
    }

    #[test]
    fn on_a_touch_screen_one_finger_taps_the_caret_in_held_selects_and_moves_the_page_up_and_down() {
        let mut h = three_pages_on_a_phone();
        h.height = 500.0;
        h.frames(30, vec![], Modifiers::NONE);
        let page = h.app.last_page_rect;
        let sc = h.app.scale_of(page);
        let line = page.min + h.app.doc.setup.margin_origin() * sc + egui::vec2(0.0, 6.0 * sc);
        // A tap in the line puts the caret there, and asks for the keyboard.
        finger_down(&mut h, line + egui::vec2(40.0, 0.0));
        finger_up(&mut h, line + egui::vec2(40.0, 0.0));
        h.frames(5, vec![], Modifiers::NONE);
        let tapped = h.app.caret;
        assert!(tapped > 0 && tapped < 17 && !h.app.has_selection(), "caret at {tapped}");
        assert!(h.app.writing.is_some());

        // Held still, then drawn along the line, it selects.
        finger_down(&mut h, line + egui::vec2(2.0, 0.0));
        h.frames(40, vec![], Modifiers::NONE);
        for k in 1..=10 {
            finger_to(&mut h, line + egui::vec2(2.0 + 8.0 * k as f32, 0.0));
        }
        finger_up(&mut h, line + egui::vec2(82.0, 0.0));
        assert!(h.app.has_selection(), "selected from {} to {}", h.app.anchor, h.app.caret);
        assert_eq!(h.app.target, 0);

        // Up and down, the page goes with the finger (on a phone it is taller than the view).
        let was = h.app.last_page_rect;
        swipe(&mut h, page.center() + egui::vec2(0.0, 60.0), egui::vec2(4.0, -150.0));
        let now = h.app.last_page_rect;
        assert!(now.top() < was.top() - 100.0 && (now.left() - was.left()).abs() < 1.0, "{was:?} → {now:?}");
        assert_eq!(h.app.target, 0);
    }

    #[test]
    fn on_a_phone_a_fitted_page_shorter_than_the_screen_moves_with_the_finger_and_stays() {
        let mut h = three_pages_on_a_phone();
        h.height = 900.0;
        h.frames(30, vec![], Modifiers::NONE);
        let was = h.app.last_page_rect;
        assert!(h.app.fit && was.height() < 700.0, "fitted, and all of it in sight: {was:?}");
        swipe(&mut h, was.center(), egui::vec2(3.0, 120.0));
        h.frames(60, vec![], Modifiers::NONE);
        let now = h.app.last_page_rect;
        assert!(now.top() > was.top() + 100.0, "it stays where the finger took it: {was:?} → {now:?}");
        assert!((now.width() - was.width()).abs() < 0.5 && !h.app.fit, "no longer fitted, at the same size");
        assert_eq!(h.app.target, 0);
        // Fit puts it back.
        h.key(Key::Num0, Modifiers::COMMAND);
        h.frames(90, vec![], Modifiers::NONE);
        assert!(h.app.fit && (h.app.last_page_rect.top() - was.top()).abs() < 1.0);
    }

    /// Two fingers from `a` and `b` to `a2` and `b2`, as eframe tells it in a browser (seen there): the
    /// first finger's press, then its touch with the press again; the second's press where it is,
    /// then its touch with a press where the first is. Moving, the pointer follows the first;
    /// either lifting lets the pointer go.
    fn pinch(h: &mut Harness, a: egui::Pos2, b: egui::Pos2, a2: egui::Pos2, b2: egui::Pos2) {
        let touch = |id: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None };
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        finger_down(h, a);
        h.frames(1, vec![button(b, true)], Modifiers::NONE);
        h.frames(1, vec![button(a, true), touch(2, egui::TouchPhase::Start, b)], Modifiers::NONE);
        for k in 1..=20 {
            let t = k as f32 / 20.0;
            let (p, q) = (a + (a2 - a) * t, b + (b2 - b) * t);
            h.frames(1, vec![egui::Event::PointerMoved(p), touch(1, egui::TouchPhase::Move, p), touch(2, egui::TouchPhase::Move, q)], Modifiers::NONE);
        }
        h.frames(1, vec![button(a2, false), egui::Event::PointerGone, touch(2, egui::TouchPhase::End, b2)], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        h.frames(1, vec![button(a2, false), egui::Event::PointerGone, touch(1, egui::TouchPhase::End, a2)], Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
    }

    #[test]
    fn a_new_page_slides_the_thumb_on_without_a_jump_back_lying_or_standing() {
        for side in [ui::BarSide::Bottom, ui::BarSide::Left] {
            let mut h = Harness::new();
            h.app.bar.side = side;
            for _ in 0..3 {
                h.key(Key::Enter, Modifiers::COMMAND);
            }
            h.frames(120, vec![], Modifiers::NONE);
            let along = |r: egui::Rect| if side == ui::BarSide::Bottom { r.center().x } else { r.center().y };
            let mut was = along(thumb(&h).expect("the thumb"));
            let new_page = if side == ui::BarSide::Bottom { "+ New page" } else { "+" };
            let at = h.widget_rect(new_page).expect("New page").center();
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            // Pressed and let go a frame at a time, the thumb looked at after each.
            let events = [vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]];
            for (k, events) in events.into_iter().chain(std::iter::repeat_with(Vec::new).take(90)).enumerate() {
                h.frames(1, events, Modifiers::NONE);
                let now = along(thumb(&h).expect("the thumb"));
                assert!(now >= was - 0.5, "{side:?}, frame {k}: the thumb went back from {was} to {now}");
                was = now;
            }
            assert_eq!(h.app.doc.pages(), 5);
        }
    }

    #[test]
    fn a_note_on_a_line_stays_put_while_typing_next_to_it() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("first line\nsecond line");
        let ctx = h.ctx.clone();
        h.app.add_note(&ctx);
        h.frames(3, vec![], Modifiers::NONE);
        let note = h.app.doc.notes[0].clone();
        assert_eq!((note.start, note.end), (11,22), "the note covers the line the cursor was on");
        // The note editor grabs the keyboard when it opens...
        h.type_text("remember");
        assert_eq!(h.app.doc.notes[0].text, "remember");
        assert_eq!(h.app.doc.visible_text(), "first line\nsecond line");
        // ...and the page gets it back after Escape.
        h.key(Key::Escape, Modifiers::NONE);
        h.type_text("!"); // typed right after the note's end: not part of it
        assert_eq!(h.app.doc.visible_text(), "first line\nsecond line!");
        assert_eq!((h.app.doc.notes[0].start, h.app.doc.notes[0].end), (11, 22));
    }

    #[test]
    fn going_to_a_post_it_moves_the_pages_in_between_together() {
        let mut h = Harness::new();
        h.app.appearance = Appearance::Paperstack;
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..4 {
            h.type_text("page");
            h.key(Key::Enter, Modifiers::COMMAND);
        }
        h.frames(120, vec![], Modifiers::NONE);
        let start = h.app.doc.spans[1].start;
        h.app.doc.notes.push(model::Note { id: 7, start, end: start + 2, text: String::new(), color: 0 });
        let ctx = h.ctx.clone();
        h.app.go_to_note(&ctx, 7);
        assert_eq!(h.app.batch.map(|b| (b.0, b.1)), Some((4, 1)));
        assert_eq!((h.app.target, h.app.caret), (1, start));
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!((h.app.batch, h.app.pos), (None, 1.0));
    }

    #[test]
    fn post_its_follow_their_line_without_overlapping_or_leaving_the_page() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..60 {
            h.type_text("a line of text\n");
        }
        // Notes on five lines close together near the bottom of page 1, and one far down the text.
        let ctx = h.ctx.clone();
        let line = |k: usize| k * "a line of text\n".chars().count();
        for k in 30..35 {
            h.app.doc.notes.push(model::Note { id: k as u64, start: line(k), end: line(k) + 4, text: String::new(), color: 0 });
        }
        h.app.doc.notes.push(model::Note { id: 99, start: line(59), end: line(59) + 4, text: String::new(), color: 1 });
        let places = h.app.note_places(&ctx);
        let page_h = h.app.doc.setup.size().y;
        for (page, list) in &places {
            for &(k, y) in list {
                assert_eq!(*page, h.app.doc.page_of(h.app.doc.notes[k].start), "a post-it is on its line's page");
                assert!(y >= 0.0 && y + notes::NOTE_SIZE <= page_h + 0.01, "inside the page: {y}");
            }
            for w in list.windows(2) {
                assert!(w[1].1 >= w[0].1 + notes::NOTE_SIZE, "no overlap: {:?}", w);
            }
        }
        assert_eq!(places.values().map(Vec::len).sum::<usize>(), 6);
    }

    #[test]
    fn post_its_do_not_change_where_pages_break() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..120 {
            h.type_text("a line of text\n");
        }
        h.frames(30, vec![], Modifiers::NONE);
        let before = h.app.doc.spans.clone();
        // Post-its near the bottom of the first page, one of them long enough for several sheets.
        let line = "a line of text\n".chars().count();
        let last_on_first = h.app.doc.spans[0].end / line - 1;
        for (id, k) in [(1, last_on_first - 1), (2, last_on_first)] {
            let text = if id == 1 { "x\n".repeat(30) } else { "short".into() };
            h.app.doc.notes.push(model::Note { id, start: k * line, end: k * line + 4, text, color: 0 });
        }
        h.app.target = 0;
        h.frames(120, vec![], Modifiers::NONE);
        h.app.set_setup(&h.ctx.clone(), h.app.doc.setup.clone()); // a full repagination
        h.frames(5, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.spans, before, "pages break at the same places with post-its on them");
        let ctx = h.ctx.clone();
        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let room = h.app.doc.setup.content_size().y;
        assert!(room - layout.height < 20.0, "the first page is filled down to its bottom margin: {} of {room}", layout.height);
    }

    #[test]
    fn a_long_note_continues_on_the_next_sheet_of_its_pad() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("a line");
        let ctx = h.ctx.clone();
        h.app.add_note(&ctx);
        h.frames(3, vec![], Modifiers::NONE);
        let id = h.app.doc.notes[0].id;
        for k in 0..20 {
            h.type_text(&format!("thought {k}\n"));
        }
        h.frames(30, vec![], Modifiers::NONE);
        let pad = h.app.pads[&id];
        assert!(pad.sheet >= 1, "the pad flipped on as the text grew: {}", pad.sheet);
        assert_eq!(pad.pos, pad.sheet as f32, "and the flip animation finished");
        assert_eq!(h.app.doc.visible_text(), "a line", "the page text is untouched");
    }

    #[test]
    fn zooming_back_to_the_fitting_size_leaves_the_page_where_it_is() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let (fit_origin, fit_zoom) = (h.app.origin, h.app.zoom);
        // Zoom in and move the page off-centre...
        h.frames(1, vec![egui::Event::Zoom(1.5)], Modifiers::NONE);
        h.app.origin += egui::vec2(-150.0, 60.0);
        h.frames(2, vec![], Modifiers::NONE);
        // ...then zoom back out to the fitting size: the page stays off-centre.
        h.frames(1, vec![egui::Event::Zoom(1.0 / 1.5)], Modifiers::NONE);
        let there = h.app.origin;
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.zoom, fit_zoom, "the zoom stops at the fitting size");
        assert_eq!(h.app.origin, there, "nothing moves the page afterwards");
        assert!((there - fit_origin).length() > 50.0 && !h.app.fit);

        // Ctrl+0 (like the Fit button) centres it, gliding there rather than jumping.
        h.frames(1, vec![egui::Event::Key { key: Key::Num0, physical_key: Some(Key::Num0), pressed: true, repeat: false, modifiers: Modifiers::COMMAND }], Modifiers::COMMAND);
        let first = (h.app.origin - there).length();
        assert!(first > 0.0 && first < (fit_origin - there).length() * 0.5, "one frame moves only part of the way ({first})");
        h.frames(60, vec![], Modifiers::NONE);
        assert!((h.app.origin - fit_origin).length() < 0.01 && h.app.fit && !h.app.fit_settling);
    }

    #[test]
    fn the_cross_on_a_post_it_deletes_it() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("first line\nsecond line");
        let ctx = h.ctx.clone();
        h.app.add_note(&ctx);
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("keep me");
        h.app.add_note(&ctx);
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.notes.len(), 2);
        let doomed = h.app.doc.notes[1].id;

        let page = h.app.last_page_rect;
        let sc = h.app.scale_of(page);
        let (k, y) = h.app.note_places(&ctx)[&0].iter().copied().find(|&(k, _)| h.app.doc.notes[k].id == doomed).unwrap();
        assert_eq!(h.app.doc.notes[k].id, doomed);
        let r = notes::note_rect(page, sc, y);
        let pos = egui::pos2(r.right() - 7.0 * sc, r.top() + 7.0 * sc);
        h.frames(2, vec![egui::Event::PointerMoved(pos)], Modifiers::NONE);
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.frames(1, vec![button(true)], Modifiers::NONE);
        h.frames(2, vec![button(false)], Modifiers::NONE);

        assert_eq!(h.app.doc.notes.len(), 1, "the clicked post-it is gone");
        assert_eq!(h.app.doc.notes[0].text, "keep me", "the other one stays");
        assert_eq!(h.app.doc.visible_text(), "first line\nsecond line");
    }

    impl Harness {
        /// A story of `chapters` one-line chapters after a contents page, the caret at the start
        /// and the first page shown. Returns how many pages the contents take up.
        fn long_contents(&mut self, chapters: usize) -> usize {
            self.frames(3, vec![], Modifiers::NONE);
            let st = self.app.typing.clone();
            let mut title = model::ParaAttrs::default();
            title.set_chapter_title(true);
            let mut flow = model::Flow { text: String::new(), styles: Vec::new() };
            for n in 1..=chapters {
                let line = format!("Chapter {n}");
                flow.styles.extend(std::iter::repeat_n(st.clone(), line.chars().count()));
                flow.styles.push(st.with_para(title));
                flow.text.push_str(&line);
                flow.text.push('\n');
            }
            self.app.doc.flow = flow;
            let ctx = self.ctx.clone();
            self.app.doc.full_paginate(&ctx, &st);
            self.app.set_caret(&ctx, 0, false);
            self.app.set_contents(&ctx, true);
            self.frames(90, vec![], Modifiers::NONE);
            assert_eq!(self.app.target, 0);
            self.app.doc.contents_pages(&ctx)
        }

        /// The page shown, once the pages have settled.
        fn shown(&mut self) -> usize {
            self.frames(90, vec![], Modifiers::NONE);
            let target = self.app.target;
            assert_eq!(self.app.pos, target as f32, "the pages settled on the page shown");
            target
        }

        /// Drag the scrollbar's thumb to page `to` of `of` and let go.
        fn scrub_to(&mut self, to: usize, of: usize) {
            let (a, b) = self.app.last_track;
            let at = |page: usize| a + (b - a) * page as f32 / (of - 1) as f32;
            let from = at(self.app.target);
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frames(1, vec![egui::Event::PointerMoved(from), button(from, true)], Modifiers::NONE);
            self.frames(1, vec![egui::Event::PointerMoved(at(to))], Modifiers::NONE);
            self.frames(30, vec![], Modifiers::NONE);
            self.frames(1, vec![button(at(to), false)], Modifiers::NONE);
        }
    }

    #[test]
    fn in_the_paperstack_pages_held_out_by_the_scrollbar_cast_no_shadow_dark_together() {
        let mut h = Harness::new();
        h.app.appearance = Appearance::Paperstack;
        h.frames(3, vec![], Modifiers::NONE);
        for _ in 0..40 {
            h.key(Key::Enter, Modifiers::COMMAND);
        }
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 0);
        h.frames(200, vec![], Modifiers::NONE);
        // Held far out, not let go: forty sheets out over the page, a sheet apart.
        let (a, b) = h.app.last_track;
        let to = a + (b - a) * 0.9;
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.frames(1, vec![egui::Event::PointerMoved(a), button(a, true)], Modifiers::NONE);
        h.frames(1, vec![egui::Event::PointerMoved(to)], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert!(h.app.held > 20.0, "held out: {}", h.app.held);
        // A sheet's shadow is six soft layers; only the sheets clear of the one above cast one.
        let shadow = egui::Color32::from_black_alpha(14);
        let layers = h.painted.iter().filter(|cs| matches!(&cs.shape, egui::Shape::Rect(r) if r.fill == shadow)).count();
        assert!(layers <= 6 * 4, "{layers} layers of shadow");
        h.frames(1, vec![button(to, false)], Modifiers::NONE);
    }

    #[test]
    fn page_keys_go_through_every_page_of_long_contents() {
        let mut h = Harness::new();
        let n = h.long_contents(120);
        assert!(n >= 3, "{n}");
        // Page Down shows each of them in turn, then the story; Page Up goes back the same way.
        for k in 1..=n {
            h.key(Key::PageDown, Modifiers::NONE);
            assert_eq!(h.app.target, k);
        }
        assert_eq!(h.shown(), n, "the story, with the caret in it");
        for k in (0..n).rev() {
            h.key(Key::PageUp, Modifiers::NONE);
            assert_eq!(h.app.target, k);
        }
    }

    #[test]
    fn swiping_goes_through_every_page_of_long_contents() {
        for look in [Appearance::Book, Appearance::Paperstack] {
            let mut h = Harness::new();
            h.app.appearance = look;
            let n = h.long_contents(120);
            let swipe = |dx| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(dx, 0.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move };
            h.frames(1, vec![egui::Event::PointerMoved(h.app.last_page_rect.center())], Modifiers::NONE);
            for k in (1..=n).chain((0..n).rev()) {
                h.frames(1, vec![swipe(if k > h.app.target { -60.0 } else { 60.0 })], Modifiers::NONE);
                h.frames(20, vec![], Modifiers::NONE);
                assert_eq!(h.app.target, k, "{look:?}: swiped to page {k}");
                h.frames(30, vec![], Modifiers::NONE); // a pause: the next swipe is a new one
            }
        }
    }

    #[test]
    fn the_scrollbar_reaches_every_page_of_long_contents() {
        for look in [Appearance::Book, Appearance::Paperstack] {
            let mut h = Harness::new();
            h.app.appearance = look;
            let n = h.long_contents(120);
            let pages = h.app.doc.pages();
            for k in [1, n - 1, n + 2, 1] {
                h.scrub_to(k, pages);
                assert_eq!(h.app.target, k, "{look:?}: let go at page {k}");
                h.frames(60, vec![], Modifiers::NONE);
                assert_eq!(h.app.pos, k as f32, "{look:?}: settled on page {k}");
            }
        }
    }

    #[test]
    fn clicks_on_a_later_page_of_the_contents_stay_there_or_follow_a_line() {
        let mut h = Harness::new();
        let n = h.long_contents(120);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 1);
        h.frames(90, vec![], Modifiers::NONE);
        let l = h.app.doc.layout_page(&ctx, 1, 1.0, &[]);
        let block = l.paras[0].contents.as_ref().unwrap();
        // Below the list, at either side: nothing to put the caret at on this page.
        for at in [egui::vec2(1.0, block.size.y + 4.0), egui::vec2(block.size.x - 1.0, block.size.y + 30.0)] {
            h.click_in_page(at);
            assert_eq!(h.app.target, 1, "still the second page of the contents");
        }
        let (r, page) = block.links[0];
        h.click_in_page(r.center().to_vec2());
        assert_eq!(h.shown(), page, "the line's chapter");
        assert!(page >= n, "a chapter, after the contents");
    }

    #[test]
    fn the_caret_stays_in_the_story_around_long_contents() {
        let mut h = Harness::new();
        let n = h.long_contents(120);
        assert_eq!((h.shown(), h.app.doc.page_of(h.app.caret)), (0, n), "the contents shown, the caret where the story starts");
        // Moving the caret shows its page; it never goes onto the contents.
        h.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!(h.shown(), n);
        h.key(Key::ArrowLeft, Modifiers::NONE);
        h.key(Key::ArrowLeft, Modifiers::NONE);
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!((h.shown(), h.app.caret), (n, 0));
        // Ctrl+End and Ctrl+Home, from a page of the contents in between.
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 1);
        h.key(Key::End, Modifiers::COMMAND);
        assert_eq!(h.shown(), h.app.last());
        h.key(Key::Home, Modifiers::COMMAND);
        assert_eq!(h.shown(), n);
    }

    #[test]
    fn typing_on_a_later_page_of_the_contents_writes_at_the_start_of_the_story() {
        let mut h = Harness::new();
        let n = h.long_contents(120);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 1);
        h.frames(90, vec![], Modifiers::NONE);
        h.type_text("Prologue ");
        assert!(h.app.doc.flow.text.starts_with("Prologue Chapter 1\n"), "{:?}", &h.app.doc.flow.text[..30]);
        assert_eq!(h.shown(), n, "the story's first page, where the typing went");
    }

    #[test]
    fn the_contents_lose_pages_with_their_chapters_without_losing_the_page_shown() {
        let mut h = Harness::new();
        let n = h.long_contents(120);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, n - 1);
        h.frames(90, vec![], Modifiers::NONE);
        // Most chapters go: the contents shrink to one page, and the page shown is still one there is.
        let end = h.app.doc.total_chars() - 1;
        let from = h.app.doc.flow.text.find("Chapter 6\n").unwrap();
        let from = h.app.doc.flow.text[..from].chars().count();
        h.app.replace_range(&ctx, from, end, "");
        assert_eq!(h.app.doc.contents_pages(&ctx), 1);
        let shown = h.shown();
        assert!(shown < h.app.doc.pages());
        // And taking out the contents keeps the story's first page in view.
        h.app.set_contents(&ctx, false);
        assert!(!h.app.doc.setup.contents);
        assert_eq!(h.shown(), 0);
    }

    #[test]
    fn the_contents_setting_is_saved_opened_and_exported_through_the_app() {
        use std::io::Read;
        let docx_text = |path: &std::path::Path| {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
            let mut xml = String::new();
            zip.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
            xml
        };
        let dir = std::env::temp_dir().join(format!("caprice-contents-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let mut h = Harness::new();
        let n = h.long_contents(60);
        let ctx = h.ctx.clone();
        assert!(h.app.unsaved(), "turning the contents on is a change to save");
        let path = dir.join("story.caprice");
        h.app.save_to(path.clone());
        assert!(!h.app.unsaved());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains(r#""contents": true"#) && !saved.contains('\u{e000}'), "a setting, not text");

        // Opened again: the same pages, the contents first.
        let mut other = Harness::new();
        other.frames(3, vec![], Modifiers::NONE);
        let octx = other.ctx.clone();
        other.app.open_path(&octx, path.clone());
        assert!(other.app.doc.setup.contents && !other.app.unsaved());
        assert_eq!(other.app.doc.contents_pages(&octx), n);
        assert_eq!(other.app.doc.spans, h.app.doc.spans);

        // Exported to Word from either: the contents field first, then the story on a new page.
        for (app, name) in [(&mut h.app, "a.docx"), (&mut other.app, "b.docx")] {
            app.export_docx_to(dir.join(name));
            let xml = docx_text(&dir.join(name));
            let toc = xml.find("TOC \\o").expect("a contents field");
            let first = xml.find("Chapter 1<").unwrap();
            assert!(xml.find("<w:t>Contents</w:t>").unwrap() < toc && toc < first);
            assert!(xml[..xml.find("Heading1").unwrap() + 60].contains("<w:pageBreakBefore/>"), "the story on a new page");
        }

        // Turned off and saved, it is gone from the file and from Word.
        h.app.set_contents(&ctx, false);
        h.app.save_to(path.clone());
        h.app.export_docx_to(dir.join("c.docx"));
        assert!(std::fs::read_to_string(&path).unwrap().contains(r#""contents": false"#));
        assert!(!docx_text(&dir.join("c.docx")).contains("TOC"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ----------------------------------------------------------- the editor

    impl Harness {
        fn shift(&mut self, key: Key) {
            self.key(key, Modifiers::SHIFT);
        }

        fn text(&self) -> String {
            self.app.doc.visible_text().to_owned()
        }

        /// Click at a point given relative to the writing area of the current page.
        fn click_in_page(&mut self, rel: egui::Vec2) {
            let rect = self.app.last_page_rect;
            let sc = self.app.scale_of(rect);
            let pos = rect.min + self.app.doc.setup.margin_origin() * sc + rel * sc;
            self.frames(1, vec![egui::Event::PointerMoved(pos)], Modifiers::NONE);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frames(1, vec![button(true)], Modifiers::NONE);
            self.frames(1, vec![button(false)], Modifiers::NONE);
            self.frames(2, vec![], Modifiers::NONE);
        }

        /// Where a point of the writing area (in page points) is on screen.
        fn in_page(&self, rel: egui::Vec2) -> egui::Pos2 {
            let rect = self.app.last_page_rect;
            rect.min + (self.app.doc.setup.margin_origin() + rel) * self.app.scale_of(rect)
        }

        fn press_at(&mut self, pos: egui::Pos2, pressed: bool) {
            let e = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frames(1, vec![egui::Event::PointerMoved(pos), e], Modifiers::NONE);
        }

        /// Click the button labelled `label`, or the text field with that hint, found as a screen
        /// reader finds it.
        fn click_widget(&mut self, label: &str) {
            self.ctx.enable_accesskit();
            self.frames(1, vec![], Modifiers::NONE);
            let nodes = self.access.as_ref().map_or(&[][..], |t| &t.nodes[..]);
            let r = find_widget(nodes, label).unwrap_or_else(|| panic!("no button {label:?}"));
            let at = egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
            self.press_at(at, true);
            self.press_at(at, false);
            self.frames(2, vec![], Modifiers::NONE);
        }

        /// Pick a paragraph style ("Normal text", "Title", "Subtitle", "Heading 1", "Heading 2",
        /// "Heading 3", "Chapter") from the style menu.
        fn pick_style(&mut self, style: &str) {
            self.click_widget("Paragraph style");
            self.click_widget(style);
        }
    }

    impl Harness {
        /// A finger's tap on the button labelled `label`, as eframe tells it in a browser: the
        /// pointer's press, the touch with the press again, the pointer let go, and the touch's end
        /// letting it go again.
        fn tap_widget(&mut self, label: &str) {
            let r = self.widget_rect(label).unwrap_or_else(|| panic!("no button {label:?}"));
            let at = r.center();
            let touch = |phase| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos: at, force: None };
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            platform::set_pressed_by_finger(true);
            self.frames(1, vec![egui::Event::PointerMoved(at), button(true)], Modifiers::NONE);
            self.frames(1, vec![button(true), touch(egui::TouchPhase::Start)], Modifiers::NONE);
            self.frames(1, vec![button(false)], Modifiers::NONE);
            self.frames(1, vec![button(false), egui::Event::PointerGone, touch(egui::TouchPhase::End)], Modifiers::NONE);
            self.frames(2, vec![], Modifiers::NONE);
        }
    }

    /// Where the button labelled `label`, or the field with that hint, is. A window titled the same
    /// is not it.
    impl Harness {
        /// A click on the button labelled `label` nearest under the text `near` painted last frame:
        /// one of many alike, as the eye finds it (the order of the window's nodes says nothing of
        /// where they are).
        fn click_under(&mut self, label: &str, near: &str) {
            self.ctx.enable_accesskit();
            self.frames(1, vec![], Modifiers::NONE);
            let from = self.painted_at(near).unwrap_or_else(|| panic!("no {near:?} painted"));
            let nodes = self.access.as_ref().map_or(&[][..], |t| &t.nodes[..]);
            let centre = |r: &egui::accesskit::Rect| egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
            let at = nodes.iter().filter(|(_, n)| n.label() == Some(label) && n.role() == egui::accesskit::Role::Button)
                .filter_map(|(_, n)| n.bounds()).map(|r| centre(&r)).filter(|c| c.y > from.y)
                .min_by(|a, b| a.distance(from).total_cmp(&b.distance(from)))
                .unwrap_or_else(|| panic!("no button {label:?} under {near:?}"));
            self.press_at(at, true);
            self.press_at(at, false);
            self.frames(2, vec![], Modifiers::NONE);
        }
    }

    fn find_widget(nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str) -> Option<egui::accesskit::Rect> {
        use egui::accesskit::Role;
        let named = |n: &egui::accesskit::Node| {
            n.label() == Some(label) || n.placeholder() == Some(label) || (n.role() == Role::ComboBox && n.value() == Some(label))
        };
        let takes_input = |n: &egui::accesskit::Node| !matches!(n.role(), Role::Label | Role::Window | Role::GenericContainer);
        nodes.iter().find(|(_, n)| named(n) && takes_input(n)).and_then(|(_, n)| n.bounds())
    }

    /// Three pages and more of text, the caret on the first.
    fn pages_of_text(h: &mut Harness) {
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(220));
        assert!(h.app.doc.pages() >= 4, "pages: {}", h.app.doc.pages());
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 0, false);
        h.frames(120, vec![], Modifiers::NONE);
    }

    #[test]
    fn dragging_a_selection_past_the_bottom_of_the_page_goes_on_to_the_next_pages() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        assert_eq!(h.shown(), 0);
        let height = h.app.doc.setup.content_size().y;
        h.press_at(h.in_page(egui::vec2(100.0, 40.0)), true);
        let anchor = h.app.caret;
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, height / 2.0)))], Modifiers::NONE);
        // Into the bottom margin, the selection goes to the page's end without turning it.
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, height + 30.0)))], Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 0, "a little past the last line, the page stays");
        assert!(h.app.caret + 80 > h.app.doc.spans[1].start, "the selection reaches the last line");
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, height + 60.0)))], Modifiers::NONE);
        h.frames(40, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 1, "the next page comes up");
        assert_eq!(h.app.anchor, anchor, "the selection still starts where the drag began");
        assert!(h.app.caret >= h.app.doc.spans[1].start, "the selection reaches onto it");
        // Held there, the pages go on turning, one at a time.
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 2);
        // Back up into the page, the selection ends where the pointer is.
        let at = h.in_page(egui::vec2(100.0, height / 2.0));
        h.frames(1, vec![egui::Event::PointerMoved(at)], Modifiers::NONE);
        h.press_at(at, false);
        h.frames(120, vec![], Modifiers::NONE);
        assert_eq!(h.shown(), 2, "no more pages turn");
        assert_eq!(h.app.anchor, anchor);
        let (a, b) = h.app.selection();
        assert!(a == anchor && b > h.app.doc.spans[2].start && b < h.app.doc.spans[2].end, "{a}..{b}");
    }

    #[test]
    fn dragging_a_selection_past_the_top_of_the_story_does_not_turn_onto_the_contents() {
        let mut h = Harness::new();
        let n = h.long_contents(120);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, n);
        assert_eq!(h.shown(), n);
        h.press_at(h.in_page(egui::vec2(100.0, 60.0)), true);
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, -60.0)))], Modifiers::NONE);
        h.frames(100, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, n);
        h.press_at(h.in_page(egui::vec2(100.0, -60.0)), false);
        assert_eq!((h.shown(), h.app.selection()), (n, (0, h.app.anchor)), "selected back to the story's start");
    }

    #[test]
    fn dragging_a_selection_past_the_top_of_the_page_goes_back_to_the_pages_before() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 2);
        assert_eq!(h.shown(), 2);
        let height = h.app.doc.setup.content_size().y;
        h.press_at(h.in_page(egui::vec2(100.0, height / 2.0)), true);
        let anchor = h.app.caret;
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, 40.0)))], Modifiers::NONE);
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, -30.0)))], Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 2, "a little above the first line, the page stays");
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, -60.0)))], Modifiers::NONE);
        h.frames(40, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 1, "the page before comes up");
        assert!(h.app.caret < h.app.doc.spans[2].start, "the selection reaches back onto it");
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.target, 0);
        let at = h.in_page(egui::vec2(100.0, height / 2.0));
        h.frames(1, vec![egui::Event::PointerMoved(at)], Modifiers::NONE);
        h.press_at(at, false);
        assert_eq!(h.shown(), 0, "no more pages turn");
        let (a, b) = h.app.selection();
        assert!(b == anchor && a > 0 && a < h.app.doc.spans[0].end, "{a}..{b}");
    }

    #[test]
    fn a_loop_drawn_with_the_pen_selects_the_text_inside_it() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("first line\nsecond line\nthird line");
        h.key(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(h.app.pen);

        // A loop around the second line (chars 11..22), drawn in screen points.
        let ctx = h.ctx.clone();
        let layout = h.app.page_layout(&ctx, 0, 1.0);
        let (l, r) = (layout.caret_rect(11, true), layout.caret_rect(22, true));
        let (x0, x1, y0, y1) = (l.left() - 4.0, r.right() + 4.0, l.top() + 1.0, l.bottom() - 1.0);
        let rect = h.app.last_page_rect;
        let sc = h.app.scale_of(rect);
        let at = |x: f32, y: f32| rect.min + h.app.doc.setup.margin_origin() * sc + egui::vec2(x, y) * sc;
        let corners = [at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1), at(x0, y0)];
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.frames(1, vec![egui::Event::PointerMoved(corners[0])], Modifiers::NONE);
        h.frames(1, vec![button(corners[0], true)], Modifiers::NONE);
        for w in corners.windows(2) {
            for k in 1..=8 {
                h.frames(1, vec![egui::Event::PointerMoved(w[0] + (w[1] - w[0]) * k as f32 / 8.0)], Modifiers::NONE);
            }
        }
        h.frames(1, vec![button(corners[4], false)], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.selection(), (11, 22), "exactly 'second line'");
        assert!(h.app.lasso.as_ref().is_some_and(|l| l.caught.is_some()), "the command menu is open");

        // A corrected version replaces the passage in one undo step.
        h.app.lasso = None;
        h.app.fake_answer(11, 22, claude::Command::Grammar, "second line, fixed");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.apply_answer(&ctx));
        assert_eq!(h.app.doc.visible_text(), "first line\nsecond line, fixed\nthird line");
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.app.doc.visible_text(), "first line\nsecond line\nthird line");

        // Once the passage has been edited, the answer no longer replaces it.
        h.app.fake_answer(11, 22, claude::Command::Grammar, "other");
        h.frames(2, vec![], Modifiers::NONE);
        h.app.toggle_pen();
        h.click_in_page(egui::vec2(l.left() + 0.5, l.center().y));
        h.type_text("my ");
        assert!(!h.app.apply_answer(&ctx));
    }

    #[test]
    fn asking_claude_by_cursor_offers_the_commands_for_a_selection_over_two_pages() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        h.app.pick_by(claude::Picking::Cursor);
        let height = h.app.doc.setup.content_size().y;

        // A click alone selects nothing and asks nothing.
        h.press_at(h.in_page(egui::vec2(100.0, height - 40.0)), true);
        h.press_at(h.in_page(egui::vec2(100.0, height - 40.0)), false);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.lasso.is_none() && !h.app.has_selection());

        // Selected from near the end of the first page into the second, as without Claude.
        h.press_at(h.in_page(egui::vec2(100.0, height - 40.0)), true);
        let from = h.app.caret;
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(100.0, height + 60.0)))], Modifiers::NONE);
        h.frames(40, vec![], Modifiers::NONE);
        let at = h.in_page(egui::vec2(100.0, 100.0));
        h.frames(1, vec![egui::Event::PointerMoved(at)], Modifiers::NONE);
        assert!(h.app.lasso.is_none(), "no commands while still selecting");
        h.press_at(at, false);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.shown(), 1);
        let (a, b) = h.app.selection();
        assert!(a == from && b > h.app.doc.spans[1].start, "{a}..{b}");
        let caught = h.app.lasso.as_ref().and_then(|l| l.caught).map(|(a, b, _)| (a, b));
        assert_eq!(caught, Some((a, b)), "the commands are offered for the whole selection");
    }

    /// The rows of `text` painted this frame, each with whether its height shows in full
    /// (`Some(true)`), not at all (`Some(false)`), or cut by the clip (`None`).
    fn rows_shown(h: &Harness, text: &str) -> Vec<(String, Option<bool>)> {
        let mut rows = Vec::new();
        for cs in &h.painted {
            let egui::Shape::Text(t) = &cs.shape else { continue };
            if t.galley.text() != text {
                continue;
            }
            for row in &t.galley.rows {
                // Rows are cut from below or above; a tenth of a point either way is rounding.
                let (r, clip) = (row.rect().translate(t.pos.to_vec2()).y_range(), cs.clip_rect.y_range());
                let overlap = r.max.min(clip.max) - r.min.max(clip.min);
                let shown = if overlap >= r.span() - 0.1 { Some(true) } else if overlap <= 0.1 { Some(false) } else { None };
                rows.push((row.text(), shown));
            }
        }
        rows
    }

    #[test]
    fn saving_again_says_saved_again() {
        let dir = std::env::temp_dir().join(format!("caprice-saved-again-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.path = Some(dir.join("story.caprice"));
        let says_saved = |h: &Harness| h.painted.iter().any(|cs| matches!(&cs.shape, egui::Shape::Text(t) if t.galley.text() == "saved"));

        h.type_text("Once.");
        h.key(Key::S, Modifiers::COMMAND);
        assert!(says_saved(&h));
        h.frames(300, vec![], Modifiers::NONE);
        assert!(!says_saved(&h), "the message goes after a few seconds");
        // The same message a second time shows like the first.
        h.type_text(" Twice.");
        h.key(Key::S, Modifiers::COMMAND);
        assert!(says_saved(&h));
        let _ = std::fs::remove_dir_all(&dir);
    }

    impl Harness {
        /// Click the "‹" (`back`) or "›" of the sheet counter of the first post-it on the page shown,
        /// where it is drawn.
        fn turn_post_it(&mut self, back: bool) {
            let (rect, ctx) = (self.app.last_page_rect, self.ctx.clone());
            let sc = self.app.scale_of(rect);
            let (k, y) = self.app.note_places(&ctx)[&self.app.target][0];
            let note = &self.app.doc.notes[k];
            let n = notes::sheet_count(&ctx, &note.text, sc);
            let (_, r) = notes::sheet_counter(&ctx, notes::note_rect(rect, sc, y), sc, self.app.pad(note.id).sheet, n);
            let at = if back { r.left_center() + egui::vec2(2.0, 0.0) } else { r.right_center() - egui::vec2(2.0, 0.0) };
            self.press_at(at, true);
            self.press_at(at, false);
            self.frames(30, vec![], Modifiers::NONE);
        }
    }

    /// The middle, across, of everything painted in a green post-it's colour (the only green on screen).
    fn green_post_it_x(h: &Harness) -> Option<f32> {
        let green = |c: egui::Color32| c.a() > 100 && c.g() as i32 > c.r() as i32 + 40 && c.g() as i32 > c.b() as i32 + 40;
        let mut xs = Vec::new();
        for cs in &h.painted {
            match &cs.shape {
                egui::Shape::Mesh(m) => xs.extend(m.vertices.iter().filter(|v| green(v.color)).map(|v| v.pos.x)),
                egui::Shape::Rect(r) if green(r.fill) => xs.extend([r.rect.left(), r.rect.right()]),
                _ => {}
            }
        }
        (!xs.is_empty()).then(|| (xs.iter().fold(f32::MAX, |a, &b| a.min(b)) + xs.iter().fold(f32::MIN, |a, &b| a.max(b))) / 2.0)
    }

    #[test]
    fn in_a_book_a_new_page_slides_in_as_the_old_one_turns_over_with_its_post_it() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.app.appearance, Appearance::Book);
        h.type_text("A page with a post-it.");
        h.app.doc.notes.push(model::Note { id: 50, start: 0, end: 6, text: "Green.".into(), color: 2 });
        h.frames(3, vec![], Modifiers::NONE);
        let page = h.app.last_page_rect;
        let start = green_post_it_x(&h).unwrap();
        assert!(start > page.right(), "it sticks out on the right");

        h.click_widget("+ New page");
        let (mut xs, mut new_page_lefts, mut moving) = (vec![start], Vec::new(), 0);
        for _ in 0..120 {
            h.frames(1, vec![], Modifiers::NONE);
            moving += usize::from(h.app.pos != h.app.target as f32);
            xs.extend(green_post_it_x(&h));
            // Flat paper right of the page's place: the new page, still on its way in.
            let flat = h.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.fill == theme::PAPER && r.rect.width() > page.width() * 0.9 => Some(r.rect.left()),
                _ => None,
            });
            new_page_lefts.extend(flat.filter(|&x| x > page.left() + 1.0));
        }
        let seconds = moving as f32 / 60.0;
        assert!((0.8..1.1).contains(&seconds), "slow enough to follow: {seconds} s");
        assert!(new_page_lefts.iter().any(|&x| x > page.center().x), "the new page slides in from the right: {new_page_lefts:?}");
        assert!(new_page_lefts.windows(2).all(|w| w[1] <= w[0]), "coming in steadily: {new_page_lefts:?}");
        assert_eq!((h.app.doc.pages(), h.app.target), (2, 1), "on the new page");
        let end = *xs.last().unwrap();
        assert!(end < page.left(), "its page lies turned over on the left, the post-it's back showing: {end}");
        let jump = xs.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < page.width() / 3.0, "it goes over with its page, not in one jump of {jump}: {xs:?}");
    }

    #[test]
    fn on_a_paperstack_a_new_page_slides_in_as_the_old_one_goes_into_the_pile_with_its_post_it() {
        let mut h = Harness::new();
        h.app.appearance = Appearance::Paperstack;
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("A page with a post-it.");
        h.app.doc.notes.push(model::Note { id: 50, start: 0, end: 6, text: "Green.".into(), color: 2 });
        h.frames(3, vec![], Modifiers::NONE);
        let page = h.app.last_page_rect;
        let start = green_post_it_x(&h).unwrap();
        assert!(start > page.right(), "it sticks out on the right");

        h.click_widget("+ New page");
        let (mut xs, mut new_page_lefts, mut moving) = (vec![start], Vec::new(), 0);
        for _ in 0..120 {
            h.frames(1, vec![], Modifiers::NONE);
            moving += usize::from(h.app.pos != h.app.target as f32);
            xs.extend(green_post_it_x(&h));
            let flat = h.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.fill == theme::PAPER && r.rect.width() > page.width() * 0.9 => Some(r.rect.left()),
                _ => None,
            });
            new_page_lefts.extend(flat.filter(|&x| x > page.left() + 1.0));
        }
        let seconds = moving as f32 / 60.0;
        assert!((0.8..1.1).contains(&seconds), "as unhurried as in a book: {seconds} s");
        assert!(new_page_lefts.iter().any(|&x| x > page.center().x), "the new page slides in from the right: {new_page_lefts:?}");
        assert_eq!((h.app.doc.pages(), h.app.target), (2, 1), "on the new page");
        let end = *xs.last().unwrap();
        assert!(end < page.left(), "its page lies in the pile on the left: {end}");
        let jump = xs.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < page.width() / 3.0, "it goes into the pile with its page, not in one jump of {jump}: {xs:?}");
    }

    /// What a backspace that takes a page away shows, frame by frame for two seconds: where the green
    /// post-it is, where the page going out is (flat paper right of the page's place), and how long
    /// the slide-out lasted.
    struct SlideOut {
        post_it_xs: Vec<f32>,
        leaving_lefts: Vec<f32>,
        seconds: f32,
    }

    fn backspace_and_watch(h: &mut Harness, during: impl Fn(&mut Harness, usize)) -> SlideOut {
        let page = h.app.last_page_rect;
        let e = egui::Event::Key { key: Key::Backspace, physical_key: Some(Key::Backspace), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frames(1, vec![e], Modifiers::NONE);
        assert!(h.app.slide_out.is_some(), "the page slides out");
        let mut out = SlideOut { post_it_xs: Vec::new(), leaving_lefts: Vec::new(), seconds: 0.0 };
        for k in 0..120 {
            during(h, k);
            h.frames(1, vec![], Modifiers::NONE);
            out.seconds += if h.app.slide_out.is_some() { 1.0 / 60.0 } else { 0.0 };
            out.post_it_xs.extend(green_post_it_x(h));
            let flat = h.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.fill == theme::PAPER && r.rect.width() > page.width() * 0.9 => Some(r.rect.left()),
                _ => None,
            });
            out.leaving_lefts.extend(flat.filter(|&x| x > page.left() + 1.0));
        }
        assert_eq!(h.app.slide_out, None, "it is gone");
        out
    }

    /// The post-it goes from the pile on the left back onto its page, turning with it, while the page
    /// taken away goes out to the right as long as a new page takes to come in.
    fn assert_turns_back(h: &Harness, start: f32, seen: &SlideOut) {
        let page = h.app.last_page_rect;
        let lefts = &seen.leaving_lefts;
        assert!(lefts.iter().any(|&x| x > page.center().x), "the page slides out to the right: {lefts:?}");
        assert!(lefts.windows(2).all(|w| w[1] >= w[0]), "going out steadily: {lefts:?}");
        assert!((0.8..1.1).contains(&seen.seconds), "as unhurried as a new page coming in: {} s", seen.seconds);
        let xs: Vec<f32> = std::iter::once(start).chain(seen.post_it_xs.iter().copied()).collect();
        let end = *xs.last().unwrap();
        assert!(end > page.right(), "the page before lies flat again, its post-it on the right: {end}");
        let jump = xs.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < page.width() / 3.0, "it turns back with its page, not in one jump of {jump}: {xs:?}");
    }

    #[test]
    fn in_a_book_a_backspaced_page_slides_out_as_the_one_before_turns_back_with_its_post_it() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.app.appearance, Appearance::Book);
        h.type_text("A page with a post-it.");
        h.app.doc.notes.push(model::Note { id: 50, start: 0, end: 6, text: "Green.".into(), color: 2 });
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(120, vec![], Modifiers::NONE);
        let start = green_post_it_x(&h).unwrap();
        assert!(start < h.app.last_page_rect.left(), "its page lies turned over on the left: {start}");

        let seen = backspace_and_watch(&mut h, |_, _| {});
        assert_eq!((h.app.doc.pages(), h.app.target), (1, 0));
        assert_turns_back(&h, start, &seen);
    }

    #[test]
    fn in_a_book_a_page_backspaced_away_between_others_turns_the_one_before_back_too() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("One.");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.type_text("Two, with a post-it.");
        let two = h.app.doc.spans[1].start;
        h.app.doc.notes.push(model::Note { id: 50, start: two, end: two + 3, text: "Green.".into(), color: 2 });
        h.key(Key::Enter, Modifiers::COMMAND);
        h.type_text("Three.");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.type_text("Four.");
        // To the start of page three, with page four still ahead in the book.
        let ctx = h.ctx.clone();
        let three = h.app.doc.spans[2].start;
        h.app.set_caret(&ctx, three, false);
        h.frames(120, vec![], Modifiers::NONE);
        assert_eq!((h.app.doc.pages(), h.app.target), (4, 2));
        let start = green_post_it_x(&h).unwrap();
        assert!(start < h.app.last_page_rect.left(), "page two lies turned over on the left: {start}");

        let seen = backspace_and_watch(&mut h, |_, _| {});
        assert_eq!((h.app.doc.pages(), h.app.target), (3, 1));
        assert!(h.app.doc.flow.text.contains("Two, with a post-it.Three."), "{:?}", h.app.doc.flow.text);
        assert_turns_back(&h, start, &seen);
    }

    #[test]
    fn typing_while_a_backspaced_page_slides_out_goes_into_the_page_turning_back() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Before");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(120, vec![], Modifiers::NONE);
        // Typed while the page before is still turning back over the one going out.
        backspace_and_watch(&mut h, |h, k| {
            if k == 10 {
                h.frames(1, vec![egui::Event::Text(" and after".into())], Modifiers::NONE);
            }
        });
        assert_eq!((h.app.doc.pages(), h.app.target), (1, 0));
        assert_eq!(h.app.doc.flow.text.trim_end(), "Before and after");
    }

    #[test]
    fn on_a_paperstack_a_backspaced_page_slides_out_as_the_one_before_comes_back_with_its_post_it() {
        let mut h = Harness::new();
        h.app.appearance = Appearance::Paperstack;
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("A page with a post-it.");
        h.app.doc.notes.push(model::Note { id: 50, start: 0, end: 6, text: "Green.".into(), color: 2 });
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(120, vec![], Modifiers::NONE);
        let page = h.app.last_page_rect;
        let start = green_post_it_x(&h).unwrap();
        assert!(start < page.left(), "its page lies in the pile on the left: {start}");

        let seen = backspace_and_watch(&mut h, |_, _| {});
        assert_eq!((h.app.doc.pages(), h.app.target), (1, 0));
        assert!((0.8..1.1).contains(&seen.seconds), "as unhurried as in a book: {} s", seen.seconds);
        assert!(seen.leaving_lefts.iter().any(|&x| x > page.center().x), "the page slides out to the right");
        let xs: Vec<f32> = std::iter::once(start).chain(seen.post_it_xs.iter().copied()).collect();
        let end = *xs.last().unwrap();
        assert!(end > page.right(), "the page before lies flat again, its post-it on the right: {end}");
        let jump = xs.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < page.width() / 3.0, "it comes back with its page, not in one jump of {jump}: {xs:?}");
    }

    #[test]
    fn a_post_its_sheets_turn_back_as_well_as_forward() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(TWO_SCENES);
        let text = "Idea one: the roofs. Edwin climbs through the hatch and finds something. ".repeat(6);
        h.app.doc.notes.push(model::Note { id: 50, start: 0, end: 4, text, color: 0 });
        h.frames(3, vec![], Modifiers::NONE);
        h.turn_post_it(false);
        h.turn_post_it(false);
        assert_eq!(h.app.pad(50).sheet, 2, "on the third sheet");
        h.turn_post_it(true);
        assert_eq!(h.app.pad(50).sheet, 1, "back to the second");
        h.turn_post_it(true);
        assert_eq!(h.app.pad(50).sheet, 0, "and the first");

        // Also after writing on the third sheet.
        h.turn_post_it(false);
        h.turn_post_it(false);
        let ctx = h.ctx.clone();
        let y = h.app.note_places(&ctx)[&0][0].1;
        let r = notes::note_rect(h.app.last_page_rect, h.app.scale_of(h.app.last_page_rect), y);
        h.press_at(r.center(), true);
        h.press_at(r.center(), false);
        h.frames(5, vec![], Modifiers::NONE);
        assert_eq!(h.app.pad(50).sheet, 2);
        h.turn_post_it(true);
        assert_eq!(h.app.pad(50).sheet, 1, "back to the second after writing on the third");
    }

    #[test]
    fn a_post_it_shows_whole_rows_and_the_rest_on_its_next_sheet() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(TWO_SCENES);
        let text = "Idea one: the roofs. Edwin climbs through the hatch and finds something on the roof that the boy \
            left behind.\n\nIdea two: the church. They search all night and go to church in the morning as if \
            nothing had happened, and the grandfather is waiting.";
        h.app.doc.notes.push(model::Note { id: 50, start: 0, end: 4, text: text.into(), color: 0 });
        h.frames(3, vec![], Modifiers::NONE);

        let rows = rows_shown(&h, text);
        assert!(rows.len() > 10, "the note is drawn as one text: {rows:?}");
        let cut: Vec<_> = rows.iter().filter(|(_, s)| s.is_none()).collect();
        assert!(cut.is_empty(), "rows cut in half: {cut:?}");
        let first: Vec<_> = rows.iter().filter(|(_, s)| *s == Some(true)).map(|(t, _)| t.clone()).collect();
        assert!(first[0].starts_with("Idea one") && first.len() < rows.len(), "{rows:?}");

        // The counter's right half turns to the next sheet, which goes on with the next row.
        let rect = h.app.last_page_rect;
        let sc = h.app.scale_of(rect);
        let ctx = h.ctx.clone();
        let y = h.app.note_places(&ctx)[&0][0].1;
        let r = notes::note_rect(rect, sc, y);
        h.press_at(r.right_bottom() - egui::vec2(14.0, 12.0) * sc, true);
        h.press_at(r.right_bottom() - egui::vec2(14.0, 12.0) * sc, false);
        h.frames(30, vec![], Modifiers::NONE);
        let rows = rows_shown(&h, text);
        assert!(rows.iter().all(|(_, s)| s.is_some()), "{rows:?}");
        let second: Vec<_> = rows.iter().filter(|(_, s)| *s == Some(true)).map(|(t, _)| t.clone()).collect();
        let at = rows.iter().position(|(t, _)| *t == second[0]).unwrap();
        assert_eq!(rows[at - 1].0, first[first.len() - 1], "no row is skipped between the sheets");
    }

    impl Harness {
        /// Where the widget labelled `label` (or the field with that hint) was last drawn, if it was.
        fn widget_rect(&mut self, label: &str) -> Option<egui::Rect> {
            self.ctx.enable_accesskit();
            self.frames(1, vec![], Modifiers::NONE);
            let nodes = self.access.as_ref().map_or(&[][..], |t| &t.nodes[..]);
            let r = find_widget(nodes, label)?;
            Some(egui::Rect::from_min_max(egui::pos2(r.x0 as f32, r.y0 as f32), egui::pos2(r.x1 as f32, r.y1 as f32)))
        }
    }

    const SCRATCHPAD_HINT: &str = "Notes, lists, lines not yet placed… Plain text, saved with the document.";

    #[test]
    fn the_scratchpad_stays_on_the_right_as_it_is_while_pages_turn_and_is_saved() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        let story = h.app.doc.visible_text().to_owned();
        assert!(h.widget_rect(SCRATCHPAD_HINT).is_none(), "off until asked for");
        h.click_widget("Scratchpad");
        h.click_widget(SCRATCHPAD_HINT);
        h.type_text("Ask about the boy's name.\n- the hatch\n- the church");
        assert_eq!(h.app.doc.scratchpad, "Ask about the boy's name.\n- the hatch\n- the church");
        assert_eq!(h.app.doc.visible_text(), story, "nothing is typed into the story");
        assert!(h.app.unsaved());
        let at = h.widget_rect(SCRATCHPAD_HINT).expect("the scratchpad shows");
        assert!(at.left() > 1100.0 / 2.0, "on the right: {at:?}");

        // Turning pages leaves it where and as it was.
        h.click_in_page(egui::vec2(100.0, 100.0));
        for _ in 0..2 {
            h.key(Key::PageDown, Modifiers::NONE);
            h.frames(40, vec![], Modifiers::NONE);
        }
        assert_eq!(h.shown(), 2);
        assert_eq!(h.widget_rect(SCRATCHPAD_HINT), Some(at));
        assert_eq!(h.app.doc.scratchpad, "Ask about the boy's name.\n- the hatch\n- the church");

        let other = h.reopened("scratchpad");
        assert_eq!(other.app.doc.scratchpad, "Ask about the boy's name.\n- the hatch\n- the church");

        // The same button puts it away; the text stays.
        h.click_widget("Scratchpad");
        assert!(h.widget_rect(SCRATCHPAD_HINT).is_none());
        assert_eq!(h.app.doc.scratchpad, "Ask about the boy's name.\n- the hatch\n- the church");
    }

    #[test]
    fn the_review_reads_the_carets_chapter_shows_what_it_found_and_applies_a_fix_in_one_undo_step() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("The zebra chapter\nNothing here.\nThe quokka chapter\nShe walked into teh room.");
        let ctx = h.ctx.clone();
        for title in [0, 32] {
            h.app.set_caret(&ctx, title, false);
            h.app.set_para(&ctx, |p| p.set_chapter_title(true));
        }
        h.app.set_caret(&ctx, 60, false);
        h.click_widget("Claude");
        h.click_widget("Review");
        let at = h.widget_rect("Check this chapter").expect("the review shows");
        assert!(at.left() < 1200.0 / 2.0 && at.top() < 900.0 / 2.0, "on the upper left: {at:?}");
        h.click_widget("Check this chapter");
        let asked = &h.app.review.asked;
        assert!(asked.contains("The quokka chapter\nShe walked into teh room.") && !asked.contains("zebra"), "{asked}");

        let reply = r#"[{"kind": "spelling", "quote": "teh", "fix": "the", "why": "A typo."},
            {"kind": "detail", "quote": "She walked into", "fix": "", "why": "How does she walk in?"}]"#;
        h.app.fake_review(reply);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_texts().contains("\u{203a} the"), "the correction shows");
        assert_eq!(h.missing_glyphs(), Vec::<String>::new(), "every letter is in the font");
        h.click_widget("Apply");
        assert_eq!(h.app.doc.visible_text(), "The zebra chapter\nNothing here.\nThe quokka chapter\nShe walked into the room.");
        assert_eq!(h.app.review.issues.len(), 1, "the one applied is gone");
        h.key(Key::Z, Modifiers::COMMAND);
        assert!(h.app.doc.visible_text().ends_with("into teh room."), "one undo takes it back");

        // A finding without a correction shows its words in the text.
        h.click_widget("“She walked into”");
        assert_eq!(h.app.selection(), (51, 66));
        assert_eq!(h.app.selected_text(), "She walked into");
        // With a selection, the selection is what is read.
        assert!(h.widget_rect("Check the selection").is_some());
    }

    #[test]
    fn what_next_reads_the_story_before_the_caret_and_keeps_an_idea_in_the_scratchpad() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Mia found the hatch open. Edwin called up, but nobody answered.\nLater, at the church, the grandfather spoke.");
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 63, false);
        h.app.doc.story_notes = "Edwin and Mia hide a boy in the attic.".into();
        h.app.doc.scratchpad = "- the hatch\n- the church".into();
        let story = h.app.doc.visible_text().to_owned();
        h.click_widget("Claude");
        h.click_widget("What next");
        let at = h.widget_rect("Ideas for what comes next").expect("the ideas show");
        assert!(at.left() < 1200.0 / 2.0 && at.top() > 900.0 / 2.0 - 60.0, "on the lower left: {at:?}");
        h.click_widget("Where should it go? (optional: darker, more about Mia, a twist…)");
        h.type_text("darker");
        assert_eq!(h.app.doc.visible_text(), story, "the wish is not typed into the story");
        h.click_widget("Ideas for what comes next");
        let asked = &h.app.ideas.asked;
        assert!(asked.contains("Mia found the hatch open. Edwin called up, but nobody answered."), "{asked}");
        assert!(asked.contains("hide a boy") && asked.contains("- the church") && asked.contains("darker"));
        assert!(!asked.contains("grandfather"), "nothing after the caret");

        let reply = r#"[{"title": "The empty attic", "what": "The boy is gone.", "hook": "Where to?"}]"#;
        h.app.fake_ideas(reply);
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("To scratchpad");
        assert_eq!(h.app.doc.scratchpad, "- the hatch\n- the church\n\nIdea: The empty attic\nThe boy is gone.\n");
        assert_eq!(h.app.doc.visible_text(), story);

        // Asked again in an idea's direction, without the scratchpad once it is unticked.
        h.click_widget("Use the scratchpad");
        h.click_widget("More like this");
        let asked = &h.app.ideas.asked;
        assert!(asked.contains("More in this direction: The empty attic") && !asked.contains("- the church"), "{asked}");
    }

    #[test]
    fn scrolling_over_the_scratchpad_scrolls_it_and_not_the_page() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        h.app.doc.scratchpad = (1..=200).map(|n| format!("line {n}\n")).collect();
        h.click_widget("Scratchpad");
        // Zoomed in, so that scrolling over the page would move it.
        h.key(Key::Plus, Modifiers::COMMAND);
        h.frames(10, vec![], Modifiers::NONE);
        let page = h.app.last_page_rect;
        let over = h.widget_rect(SCRATCHPAD_HINT).unwrap().min + egui::vec2(60.0, 60.0); // the field runs on below the window
        let (unit, delta, phase) = (egui::MouseWheelUnit::Point, egui::vec2(0.0, -200.0), egui::TouchPhase::Move);
        let wheel = egui::Event::MouseWheel { unit, delta, modifiers: Modifiers::NONE, phase };
        h.frames(1, vec![egui::Event::PointerMoved(over)], Modifiers::NONE);
        h.frames(1, vec![wheel], Modifiers::NONE);
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.app.last_page_rect, page, "the page stays put");
        let field = h.widget_rect(SCRATCHPAD_HINT).unwrap();
        assert!(field.top() < over.y - 60.0 - 150.0, "the scratchpad scrolled: {field:?}");
    }

    #[test]
    fn claude_is_sent_only_the_marked_text_whatever_it_is_asked() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(&format!("The zebra chapter.\n{TWO_SCENES}\nThe quokka chapter."));
        h.app.doc.notes.push(model::Note { id: 50, start: 0, end: 7, text: "A platypus post-it.".into(), color: 0 });
        let (a, b) = (19, 19 + TWO_SCENES.chars().count());
        let ctx = h.ctx.clone();
        let commands = [
            claude::Command::Review,
            claude::Command::Fix,
            claude::Command::Grammar,
            claude::Command::Summarize,
            claude::Command::Ask("Why?".into()),
            claude::Command::Bridge("They hide a boy.".into()),
        ];
        for command in commands {
            h.app.ask_claude(&ctx, a, b, command.clone(), egui::Pos2::ZERO);
            let (_, sent) = h.app.asked().unwrap();
            assert!(sent.contains(TWO_SCENES), "{command:?}: {sent}");
            for elsewhere in ["zebra", "quokka", "platypus"] {
                assert!(!sent.contains(elsewhere), "{command:?} sent text from outside the marking: {sent}");
            }
        }

        // Nor do replies and drafts add any.
        h.app.fake_text("Idea one.");
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Draft it");
        let (_, sent) = h.app.asked().unwrap();
        assert!(!sent.contains("zebra") && !sent.contains("quokka"), "{sent}");
    }

    #[test]
    fn connecting_two_scenes_sends_the_marked_scenes_with_the_writers_note() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(TWO_SCENES);
        h.app.pick_by(claude::Picking::Cursor);

        // Both scenes and the gap between them, selected with the cursor.
        let ctx = h.ctx.clone();
        let end = TWO_SCENES.chars().count();
        let layout = h.app.page_layout(&ctx, 0, 1.0);
        let (from, to) = (layout.caret_rect(0, true).center(), layout.caret_rect(end, true).center());
        h.drag_in_page(from.to_vec2(), to.to_vec2());
        assert_eq!(h.app.selection(), (0, end));
        h.click_widget("Connect the scenes…");
        h.type_text("They hide a boy from far away in the attic.");
        h.click_widget("Get ideas");

        let (command, prompt) = h.app.asked().expect("Claude was asked");
        assert_eq!(command, &claude::Command::Bridge("They hide a boy from far away in the attic.".into()));
        assert!(prompt.contains(&format!("<passage>\n{TWO_SCENES}\n</passage>")), "{prompt}");
        assert!(prompt.contains("<writers_note>\nThey hide a boy from far away in the attic.\n</writers_note>"), "{prompt}");
        assert_eq!(h.app.doc.visible_text(), TWO_SCENES, "the note is not typed into the story");
    }

    /// Two scenes with a gap between them, marked, and Claude's ideas for connecting them showing.
    fn ideas_for_a_gap(h: &mut Harness) {
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(TWO_SCENES);
        let end = TWO_SCENES.chars().count();
        h.app.fake_answer(0, end, claude::Command::Bridge(String::new()), "Idea one: the roofs.\nIdea two: the church.");
        h.frames(2, vec![], Modifiers::NONE);
    }

    const TWO_SCENES: &str = "They found the hatch open.\n-----\nAfter church they sat on the wall.";

    #[test]
    fn replying_to_claude_sends_the_conversation_so_far() {
        let mut h = Harness::new();
        ideas_for_a_gap(&mut h);
        h.click_widget("Reply to Claude…");
        h.type_text("Take the church, but the grandfather knows nothing yet.");
        h.key(Key::Enter, Modifiers::NONE);

        let (_, sent) = h.app.asked().unwrap();
        let (first, conversation) = sent.split_once("<conversation_so_far>").expect("the conversation is sent");
        assert!(first.contains(&format!("<passage>\n{TWO_SCENES}\n</passage>")), "the first question goes again: {first}");
        let answered = "<your_answer>\nIdea one: the roofs.\nIdea two: the church.\n</your_answer>";
        assert!(conversation.contains(answered), "{conversation}");
        let replied = "<writers_reply>\nTake the church, but the grandfather knows nothing yet.\n</writers_reply>";
        assert!(conversation.contains(replied), "{conversation}");
        assert!(conversation.ends_with(claude::FOLLOW_UP));
        assert_eq!(h.app.doc.visible_text(), TWO_SCENES, "the reply is not typed into the story");

        // The next answer goes on from there.
        h.app.fake_text("Then the grandfather only sees them.");
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Reply to Claude…");
        h.type_text("Good.");
        h.key(Key::Enter, Modifiers::NONE);
        let (_, sent) = h.app.asked().unwrap();
        assert_eq!(sent.matches("<your_answer>").count(), 2);
        assert!(sent.contains("<your_answer>\nThen the grandfather only sees them.\n</your_answer>\n<writers_reply>\nGood."));
    }

    #[test]
    fn a_draft_fills_the_gap_in_the_marked_scenes_in_one_undo_step() {
        let mut h = Harness::new();
        ideas_for_a_gap(&mut h);
        h.click_widget("Draft it");
        let (_, sent) = h.app.asked().unwrap();
        assert!(sent.contains(claude::DRAFT), "{sent}");
        let ends = "Begin your reply with \"They found the hatch open.\" and end it with \"they sat on the wall.\".";
        assert!(sent.ends_with(ends), "the scenes' ends are named: {sent}");

        // Only the new part would replace both scenes, so it cannot be applied.
        h.app.fake_text("They ran across the square to the church.");
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Apply");
        assert_eq!(h.app.doc.visible_text(), TWO_SCENES);
        h.click_widget("Ask for changes to the draft…");
        h.type_text("Keep the scenes around it.");
        h.key(Key::Enter, Modifiers::NONE);

        // The marked scenes again, the gap filled.
        let drafted = "They found the hatch open.\nThey ran across the square to the church.\nAfter church they sat on the wall.";
        h.app.fake_text(drafted);
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Apply");
        assert_eq!(h.app.doc.visible_text(), drafted);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.app.doc.visible_text(), TWO_SCENES);
    }

    #[test]
    fn a_reply_to_a_draft_asks_for_it_revised() {
        let mut h = Harness::new();
        ideas_for_a_gap(&mut h);
        h.click_widget("Draft it");
        h.app.fake_text("They ran to the church.");
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Ask for changes to the draft…");
        h.type_text("Shorter.");
        h.key(Key::Enter, Modifiers::NONE);
        let (_, sent) = h.app.asked().unwrap();
        assert!(sent.contains("<writers_reply>\nShorter.\n</writers_reply>") && sent.contains(claude::DRAFT), "{sent}");
    }

    #[test]
    fn pinning_an_answer_puts_it_on_a_post_it_over_the_passage_once() {
        let mut h = Harness::new();
        ideas_for_a_gap(&mut h);
        h.click_widget("Pin as note");
        let pinned: Vec<_> = h.app.doc.notes.iter().map(|n| (n.start, n.end, n.text.as_str())).collect();
        assert_eq!(pinned, [(0, TWO_SCENES.chars().count(), "Idea one: the roofs.\nIdea two: the church.")]);
        h.click_widget("Pin as note");
        assert_eq!(h.app.doc.notes.len(), 1, "the same answer is pinned only once");
        assert_eq!(h.app.doc.visible_text(), TWO_SCENES);
    }

    #[test]
    fn story_notes_are_saved_and_sent_with_questions_about_the_story_but_not_corrections() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(TWO_SCENES);
        h.click_widget("Claude");
        h.click_widget("Story notes…");
        h.click_widget("Who is who, what has happened so far, what the reader must not learn yet…");
        h.type_text("Edwin and Mia hide a boy in the attic.");
        assert_eq!(h.app.doc.story_notes, "Edwin and Mia hide a boy in the attic.");
        assert_eq!(h.app.doc.visible_text(), TWO_SCENES, "the notes are not typed into the story");
        assert!(h.app.unsaved());

        let ctx = h.ctx.clone();
        let notes = "<story_notes>\nEdwin and Mia hide a boy in the attic.\n</story_notes>";
        for (command, sent) in [
            (claude::Command::Bridge(String::new()), true),
            (claude::Command::Review, true),
            (claude::Command::Ask("Why?".into()), true),
            (claude::Command::Grammar, false),
            (claude::Command::Fix, false),
        ] {
            h.app.ask_claude(&ctx, 27, 32, command.clone(), egui::Pos2::ZERO);
            assert_eq!(h.app.asked().unwrap().1.contains(notes), sent, "{command:?}");
        }

        let other = h.reopened("story-notes");
        assert_eq!(other.app.doc.story_notes, "Edwin and Mia hide a boy in the attic.");
    }

    #[test]
    fn circling_with_the_pen_takes_drags_away_from_the_cursor() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        h.app.pick_by(claude::Picking::Circle);
        h.press_at(h.in_page(egui::vec2(100.0, 40.0)), true);
        h.frames(1, vec![egui::Event::PointerMoved(h.in_page(egui::vec2(300.0, 200.0)))], Modifiers::NONE);
        h.press_at(h.in_page(egui::vec2(300.0, 200.0)), false);
        assert!(!h.app.has_selection(), "a stroke that is no loop selects nothing");
    }

    #[test]
    fn writing_never_starts_a_scene_by_itself() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.backdrop.panel = true;
        h.app.backdrop.description = "A storm at sea".into();
        h.type_text("The ship sailed on. The storm grew. ");
        h.frames(120, vec![], Modifiers::NONE);
        assert!(!h.app.backdrop.drawing(), "only the Draw button starts a picture");
    }

    /// Run frames until Claude is asked about the sentences written, and what it is asked.
    fn wait_for_reading(h: &mut Harness) -> String {
        for _ in 0..300 {
            h.frames(1, vec![], Modifiers::NONE);
            if let Some(asked) = h.app.backdrop.reading() {
                return asked.to_owned();
            }
        }
        panic!("the sentences were never read");
    }

    #[test]
    fn following_the_writing_paints_each_scene_once_the_next_one_begins() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.set_scene_mode(backdrop::Mode::Writing);
        h.frames(2, vec![], Modifiers::NONE);
        h.type_text("The harbour was full of boats. Gulls cried over the masts.\n");
        assert_eq!(h.app.open_scene_at(), Some(0), "writing opens a scene");
        // After a pause, Claude reads what was written since the scene's first sentence.
        let asked = wait_for_reading(&mut h);
        assert!(asked.contains("<scene_so_far>\nThe harbour was full of boats.\n</scene_so_far>"), "{asked}");
        assert!(asked.contains("<new_sentences>\n1. Gulls cried over the masts.\n</new_sentences>"), "{asked}");
        h.app.fake_reading("0");
        assert!(h.app.queued().is_empty(), "the scene goes on, and is not painted yet");

        // Dialogue on lines of its own, then another place: only what they say counts.
        h.type_text("\"Where is Mara?\" asked the fisherman.\nShe was up at the old house. Inside, the fire was out. ");
        let asked = wait_for_reading(&mut h);
        assert!(asked.contains("1. \"Where is Mara?\" asked the fisherman.\n2. She was up at the old house.\n3. Inside, the fire was out."), "{asked}");
        // Written on meanwhile, before it all: the scenes still begin where they did.
        let ctx = h.ctx.clone();
        h.app.replace_range(&ctx, 0, 0, "At dawn. ");
        h.app.fake_reading("3");
        let inside = h.app.doc.visible_text().find("Inside").unwrap();
        let harbour = "At dawn. The harbour was full of boats. Gulls cried over the masts.\n\"Where is Mara?\" asked the fisherman.\nShe was up at the old house.";
        assert_eq!(h.app.queued(), vec![(0, harbour.to_owned())], "the scene that ended is painted, all of it");
        assert_eq!(h.app.open_scene_at(), Some(inside), "the new one is open, partway into the line");

        // Painted once, and not again: no edits, no more questions.
        h.frames(1, vec![], Modifiers::NONE);
        assert!(h.app.queued().is_empty());
        h.frames(200, vec![], Modifiers::NONE);
        assert!(h.app.backdrop.reading().is_none() && !h.app.backdrop.drawing());
        // Writing on, only the open scene is sent along.
        let end = h.app.doc.total_chars() - 1;
        h.app.set_caret(&ctx, end, false);
        h.type_text("She lit a candle. ");
        let asked = wait_for_reading(&mut h);
        assert!(asked.contains("<scene_so_far>\nInside, the fire was out.\n</scene_so_far>\n\n<new_sentences>\n1. She lit a candle."), "{asked}");

        // Back to describing: nothing is open, read or drawn any more.
        h.app.set_scene_mode(backdrop::Mode::Described);
        assert!(h.app.open_scene_at().is_none() && h.app.backdrop.reading().is_none() && !h.app.backdrop.drawing());
        assert!(h.app.doc.scenes.iter().all(|s| !s.versions.is_empty()), "no unpainted scenes are left");
    }

    #[test]
    fn following_the_writing_begins_with_the_sentence_written_in() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("The old harbour lay still. ");
        h.app.set_scene_mode(backdrop::Mode::Writing);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.open_scene_at(), None, "what is written already is no new scene");
        h.type_text("The town woke up.");
        assert_eq!(h.app.open_scene_at(), Some(27), "the new sentence, not the one before");
        // Written into the middle of a sentence, the scene begins with that sentence.
        let ctx = h.ctx.clone();
        h.app.set_scene_mode(backdrop::Mode::Described);
        h.app.set_scene_mode(backdrop::Mode::Writing);
        h.frames(2, vec![], Modifiers::NONE);
        h.app.set_caret(&ctx, 8, false);
        h.type_text("grey ");
        assert_eq!(h.app.open_scene_at(), Some(0));
    }

    #[test]
    fn a_scene_that_names_someone_in_the_cast_is_painted_with_their_look_and_model_sheet() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let story = "Mara walked along the harbour wall.\n* * *\nThe boats knocked against the stones.\nGrandma sat by the fire.";
        h.type_text(story);
        h.click_widget("Scene");
        h.click_widget("Cast\u{2026}");
        h.click_widget("Add someone");
        h.type_text("Mara");
        h.click_widget("Also called (Grandma, the old woman)");
        h.type_text("Grandma");
        h.click_widget(cast::LOOK_HINT);
        h.type_text("A tall woman of sixty, grey braid, red scarf.");
        let mara = &h.app.doc.cast[0];
        assert_eq!((mara.name.as_str(), mara.aliases.as_str()), ("Mara", "Grandma"));
        assert_eq!(mara.look().words, "A tall woman of sixty, grey braid, red scarf.");
        assert_eq!(h.app.doc.visible_text(), story, "nothing is typed into the story");
        assert!(h.app.unsaved());

        // Her model sheet, drawn (here as if by Claude), shows in the cast window.
        let id = mara.id;
        h.app.fake_sheet(id, BLUE);
        h.sheet_shown(BLUE);

        // A scene that names her, by her name or another, is painted with her look and sheet.
        let ctx = h.ctx.clone();
        let look = "<cast>\nMara (also called Grandma): A tall woman of sixty, grey braid, red scarf.\n</cast>";
        let sheet = format!("<model_sheet name=\"Mara\">\n{BLUE}\n</model_sheet>");
        for (passage, named) in [("Mara walked", true), ("The boats", false), ("Grandma sat", true)] {
            let a = story[..story.find(passage).unwrap()].chars().count();
            let b = a + story[a..].find('\n').unwrap_or(story.len() - a);
            h.app.paint_passage(&ctx, a, b);
            let asked = h.app.backdrop.asked();
            assert!(asked.contains("<passage>"), "{asked}");
            assert_eq!(asked.contains(look) && asked.contains(&sheet), named, "{passage}: {asked}");
            assert_eq!(asked.contains("<cast>"), named);
        }

        let other = h.reopened("cast");
        let mara = &other.app.doc.cast[0];
        assert_eq!((mara.name.as_str(), mara.aliases.as_str(), mara.look().sheet.as_deref()), ("Mara", "Grandma", Some(BLUE)));
        assert_eq!(mara.look().words, "A tall woman of sixty, grey braid, red scarf.");
    }

    #[test]
    fn a_model_sheet_is_drawn_from_the_look_and_the_example_opens_from_the_cast() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("Scene");
        h.click_widget("Cast\u{2026}");
        h.click_widget("Add someone");
        h.type_text("Old Tom");
        h.click_widget(cast::LOOK_HINT);
        h.type_text("A fisherman in yellow oilskins.");
        h.click_widget("Draw a model sheet");
        assert!(h.app.cast_panel.asked().starts_with("<character>\nOld Tom: A fisherman in yellow oilskins.\n</character>"));
        // Tests never call Claude, so the drawing fails; it is not kept, and the button comes back.
        h.frames(30, vec![], Modifiers::NONE);
        assert!(!h.app.drawing_sheet());
        assert_eq!(h.app.doc.cast[0].look().sheet, None);

        h.click_widget("Delete");
        assert!(h.app.doc.cast.is_empty());
        h.click_widget("See an example");
        assert!(h.app.cast_panel.example_shown(), "the example picture is read and shown");
    }

    impl Harness {
        /// Mara and Tom in the cast, Mara named on the first page, with a peek drawn for each (as if
        /// by Claude), ready to draw.
        fn cast_who_can_peek(&mut self) -> (u64, u64) {
            self.frames(3, vec![], Modifiers::NONE);
            self.type_text("The mill stood by the river. Mara walked down to it in the rain.");
            self.add_to_cast("Mara", "a girl of ten, red coat");
            self.add_to_cast("Tom", "an old miller");
            let ids: Vec<u64> = self.app.doc.cast.iter().map(|c| c.id).collect();
            // Tom's coat is another colour, to tell them apart.
            for (&id, svg) in ids.iter().zip([peek::tests::PUPPET.to_owned(), peek::tests::PUPPET.replace("#556", "#a33")]) {
                self.app.fake_peek(id, &svg);
                self.frames(1, vec![], Modifiers::NONE);
            }
            assert!(self.app.doc.cast.iter().all(|c| c.look().peek.is_some()), "each has a peek");
            (ids[0], ids[1])
        }

        /// Frames until someone peeks out (their puppet is rendered on a thread first).
        fn until_peeking(&mut self) {
            for _ in 0..300 {
                self.frames(1, vec![], Modifiers::NONE);
                if self.app.peeks.peeking() {
                    return;
                }
            }
            panic!("no one peeked");
        }

        /// Where the part `k` of the peek was drawn last frame.
        fn peek_part(&self, k: usize) -> Option<egui::Rect> {
            self.peek_corners(k).map(|c| egui::Rect::from_points(&c))
        }

        /// The corners of part `k` of the peek last frame: the drawing's top left, top right,
        /// bottom right, bottom left (left and right swapped on the left side, mirrored).
        fn peek_corners(&self, k: usize) -> Option<[egui::Pos2; 4]> {
            self.app.peeks.drawn.iter().find(|(p, _)| *p == k).map(|(_, c)| *c)
        }
    }

    #[test]
    fn someone_named_on_the_page_peeks_out_looks_at_their_name_blinks_and_ducks_away() {
        let mut h = Harness::new();
        let (mara, _) = h.cast_who_can_peek();
        h.app.peek_now(mara);
        h.until_peeking();
        h.frames(70, vec![], Modifiers::NONE); // risen out
        let page = h.app.last_page_rect;
        let head = h.peek_part(1).expect("the head is drawn");
        // "Mara" is at the left of the line: they come out on the left, from behind the page.
        assert!(head.left() < page.left() && head.right() > page.left(), "half out from behind the left edge: {head:?} {page:?}");
        let hand = h.peek_part(4).expect("a hand holds the edge");
        assert!(hand.left() < page.left() && hand.right() > page.left(), "over the edge: {hand:?}");

        // The eyes are on the line (onto the page, to the right), then on the writer.
        let gaze = |h: &Harness| h.peek_part(2).unwrap().center().x - h.peek_part(1).unwrap().center().x;
        let on_line = gaze(&h);
        h.frames(((5.0 - 1.2) * 60.0) as usize, vec![], Modifiers::NONE);
        let on_writer = gaze(&h);
        assert!(on_line > on_writer + 1.0, "looking towards the name, then out: {on_line} then {on_writer}");

        // It blinked on the way (the lids were drawn at some frame), and is gone after.
        h.frames(90, vec![], Modifiers::NONE);
        assert!(!h.app.peeks.peeking() && h.peek_part(1).is_none(), "ducked away");
    }

    #[test]
    fn a_peek_leans_out_away_from_the_page_on_either_side() {
        // Mara named at the start of the line: the left side. At its end: the right.
        for (text, left) in [("Mara walked down to the mill.", true), ("It had rained all night on the roofs of the old town, said Mara.", false)] {
            let mut h = Harness::new();
            h.frames(3, vec![], Modifiers::NONE);
            h.type_text(text);
            h.add_to_cast("Mara", "a girl of ten");
            let id = h.app.doc.cast[0].id;
            h.app.fake_peek(id, peek::tests::PUPPET);
            h.frames(1, vec![], Modifiers::NONE);
            h.app.peek_now(id);
            h.until_peeking();
            h.frames(70, vec![], Modifiers::NONE);
            let page = h.app.last_page_rect;
            let [top_a, _, _, bottom_a] = h.peek_corners(1).unwrap();
            // The drawing's left edge of the head: on the left side it is mirrored to the outer edge.
            let out = if left { bottom_a.x - top_a.x } else { top_a.x - bottom_a.x };
            assert!(out > 1.0, "{text:?}: the top of the head leans out, away from the page: {top_a:?} over {bottom_a:?}");
            let head = h.peek_part(1).unwrap();
            let edge = if left { page.left() } else { page.right() };
            assert!(head.min.x < edge && head.max.x > edge, "{text:?}: out from behind the edge: {head:?} at {edge}");
            assert!(head.height() < page.height() * 0.2, "{text:?}: small beside the page: {head:?}");
        }
    }

    #[test]
    fn the_switch_to_stop_peeking_shows_only_once_someone_can_peek() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Mara walked down to the mill.");
        h.add_to_cast("Mara", "a girl of ten");
        h.click_widget("Scene");
        assert!(h.widget_rect("Cast peeks out").is_none(), "no one can peek yet: nothing gives the surprise away");
        h.key(Key::Escape, Modifiers::NONE);

        let id = h.app.doc.cast[0].id;
        h.app.fake_peek(id, peek::tests::PUPPET);
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Scene");
        assert!(h.widget_rect("Cast peeks out").is_some(), "now she can, it can be turned off");
        h.click_widget("Cast peeks out");
        assert!(!h.app.doc.peeks, "turned off");
    }

    #[test]
    fn a_peek_blinks_and_ducks_at_once_when_the_writer_types() {
        let mut h = Harness::new();
        let (mara, _) = h.cast_who_can_peek();
        h.app.peek_now(mara);
        h.until_peeking();
        let mut blinked = false;
        for _ in 0..150 {
            h.frames(1, vec![], Modifiers::NONE);
            blinked |= h.peek_part(3).is_some();
        }
        assert!(blinked, "the lids closed for a blink");
        h.type_text(" More.");
        assert!(h.app.doc.visible_text().ends_with("More."), "the typing goes into the story");
        h.frames(60, vec![], Modifiers::NONE);
        assert!(!h.app.peeks.peeking(), "and they duck away");
    }

    #[test]
    fn the_cast_peeks_every_minute_or_two_while_the_writer_rests_and_not_when_turned_off() {
        let mut h = Harness::new();
        h.cast_who_can_peek();
        h.wait(15.0);
        assert!(!h.app.peeks.peeking(), "not in the first seconds");
        // Writing all along (a key every two seconds), no one comes.
        for _ in 0..200 {
            h.wait(2.0);
            h.type_text("x");
            assert!(!h.app.peeks.peeking(), "not while writing");
        }
        assert!(!h.app.peeks.peeking(), "not while writing");
        h.wait(5.0);
        h.until_peeking();

        h.frames(400, vec![], Modifiers::NONE);
        h.app.doc.peeks = false;
        h.wait(400.0);
        h.wait(5.0);
        assert!(!h.app.peeks.peeking(), "turned off, no one peeks");
    }

    #[test]
    fn only_someone_named_on_the_page_peeks_out_when_the_page_names_anyone() {
        let mut h = Harness::new();
        let (mara, _) = h.cast_who_can_peek();
        h.wait(200.0);
        h.wait(5.0);
        h.until_peeking();
        let drawing = |id: u64| h.app.doc.cast.iter().find(|c| c.id == id).unwrap().look().peek.clone().unwrap();
        assert!(h.app.peeks.peeking_with(&drawing(mara)), "Mara, named on the page; Tom is not");
        h.frames(70, vec![], Modifiers::NONE);
        assert!(h.peek_part(1).unwrap().left() < h.app.last_page_rect.left(), "on the side of her name");
    }

    impl Harness {
        /// Someone added to the cast.
        fn add_to_cast(&mut self, name: &str, look: &str) {
            let (id, look_id) = (self.app.doc.take_cast_id(), self.app.doc.take_cast_id());
            let mut c = model::Character::new(id, look_id, name);
            c.looks[0].words = look.into();
            self.app.doc.cast.push(c);
        }

        /// Frames until the model sheet `svg` shows in the cast window (rendered on a thread).
        fn sheet_shown(&mut self, svg: &str) {
            for _ in 0..200 {
                self.frames(1, vec![], Modifiers::NONE);
                if self.app.cast_panel.has_sheet_shown(svg) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the model sheet never showed");
        }

        /// Who of the cast a painting of the paragraph starting at char `at` is sent with.
        fn painted_with(&mut self, at: usize) -> Vec<String> {
            let end = at + self.app.doc.visible_text().chars().skip(at).take_while(|&c| c != '\n').count();
            let ctx = self.ctx.clone();
            self.app.paint_passage(&ctx, at, end);
            let asked = self.app.backdrop.asked();
            self.app.doc.cast.iter().filter(|c| asked.contains(&format!("\n{}: ", c.name))).map(|c| c.name.clone()).collect()
        }
    }

    #[test]
    fn a_passage_that_names_no_one_is_painted_with_those_named_just_before_it() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.add_to_cast("Lion Boy", "a thin boy with a mane of red hair");
        h.add_to_cast("Mara", "a tall woman of sixty, grey braid");
        let story = ["Lion Boy climbed up to the attic.", "They had hidden him behind the trunks.", "Mara heard steps on the stairs.",
            "She held her breath.", "* * *", "He woke at dawn.", "The light came in.", "Lion Boy sat up.", "The roof creaked.",
            "Rain fell.", "Wind blew.", "Then all was still."];
        h.type_text(&story.join("\n"));
        let starts: Vec<usize> = story.iter().scan(0, |at, p| { let s = *at; *at += p.chars().count() + 1; Some(s) }).collect();
        let lion = vec!["Lion Boy".to_owned()];
        assert_eq!(h.painted_with(starts[0]), lion, "named");
        assert_eq!(h.painted_with(starts[1]), lion, "carried on from the paragraph before");
        assert_eq!(h.painted_with(starts[3]), vec!["Mara".to_owned()], "only those named nearest");
        assert!(h.painted_with(starts[5]).is_empty(), "not across a starred line");
        assert_eq!(h.painted_with(starts[11]), Vec::<String>::new(), "not more than a few paragraphs back");
        assert_eq!(h.painted_with(starts[10]), lion, "but a few");

        // A description is painted with whom it names, and no one else.
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, starts[1] + 3, false);
        h.app.backdrop.description = "The attic at night, moonlight on the trunks.".into();
        h.app.draw_backdrop(&ctx);
        assert!(!h.app.backdrop.asked().contains("<cast>"));

        // Nor across a chapter title.
        h.app.set_caret(&ctx, starts[2], false);
        h.pick_style("Chapter");
        assert!(h.painted_with(starts[3]).is_empty(), "{:?}", h.app.doc.para_attrs_at(starts[2]).kind);
    }

    #[test]
    fn the_list_of_scenes_says_who_each_was_painted_with_and_paints_again_with_those_chosen() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.add_to_cast("Lion Boy", "a thin boy with a mane of red hair");
        h.add_to_cast("Mara", "a tall woman of sixty, grey braid");
        h.type_text("Lion Boy climbed up to the attic.\nThe trunks were dusty.");
        h.app.fake_painting_of(0, 33, BLUE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.scenes[0].people, vec!["Lion Boy".to_owned()], "the scene keeps who it was painted with");

        h.click_widget("Scene");
        h.click_widget("All scenes (1)\u{2026}");
        h.click_widget("People");
        h.click_widget("Mara");
        let scene = &h.app.doc.scenes[0];
        assert_eq!((scene.people.clone(), scene.chosen), (vec!["Lion Boy".to_owned(), "Mara".to_owned()], true));

        h.click_widget("Paint again");
        let asked = h.app.backdrop.asked();
        assert!(asked.contains("\nLion Boy: ") && asked.contains("\nMara: "), "{asked}");
        // Painting its paragraph again keeps the people chosen too.
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.painted_with(0), vec!["Lion Boy".to_owned(), "Mara".to_owned()]);

        let other = h.reopened("scene-people");
        let scene = &other.app.doc.scenes[0];
        assert_eq!((scene.people.clone(), scene.chosen), (vec!["Lion Boy".to_owned(), "Mara".to_owned()], true));
    }

    #[test]
    fn someone_can_keep_several_looks_and_scenes_get_the_one_in_use() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.add_to_cast("Mara", "A girl of ten in a blue smock.");
        let id = h.app.doc.cast[0].id;
        h.app.fake_sheet(id, BLUE);
        h.type_text("Mara ran down to the harbour.");
        let painted = |h: &mut Harness| {
            let ctx = h.ctx.clone();
            h.app.paint_passage(&ctx, 0, 29);
            let asked = h.app.backdrop.asked().to_owned();
            let words = h.app.doc.cast[0].looks.iter().position(|l| asked.contains(&format!("Mara: {}", l.words)));
            (words, asked.contains(BLUE), asked.contains(RED))
        };
        assert_eq!(painted(&mut h), (Some(0), true, false));

        // Another look, starting from the words of the one in use, kept beside it but not in use.
        h.frames(30, vec![], Modifiers::NONE);
        h.click_widget("Scene");
        h.click_widget("Cast\u{2026}");
        h.sheet_shown(BLUE);
        h.click_widget("Add a look");
        h.type_text("old");
        let mara = &h.app.doc.cast[0];
        assert_eq!((mara.looks.len(), mara.active, mara.looks[1].label.as_str()), (2, 0, "old"));
        assert_eq!(mara.looks[1].words, "A girl of ten in a blue smock.");
        h.frames(10, vec![], Modifiers::NONE);
        let window = h.ctx.memory(|m| m.area_rect(egui::Id::new("cast"))).unwrap();
        assert!(window.width() < 420.0, "the window keeps its width: {window:?}");
        assert_eq!(painted(&mut h), (Some(0), true, false), "the look in use is still the girl");
        h.app.doc.cast[0].looks[1].words = "A woman of sixty, grey braid, red scarf.".into();

        // Put in use, scenes get its words, and no sheet until it has its own.
        h.click_widget("old");
        assert_eq!(h.app.doc.cast[0].active, 1);
        assert_eq!(painted(&mut h), (Some(1), false, false));
        h.app.fake_sheet(id, RED);
        h.sheet_shown(RED);
        assert_eq!(painted(&mut h), (Some(1), false, true));

        // Switching back finds the girl as she was, sheet and all.
        h.click_widget("Look 1");
        assert_eq!(painted(&mut h), (Some(0), true, false));
        let other = h.reopened("looks");
        let mara = &other.app.doc.cast[0];
        assert_eq!((mara.looks.len(), mara.active, mara.looks[1].label.as_str()), (2, 0, "old"));
        assert_eq!((mara.looks[0].sheet.as_deref(), mara.looks[1].sheet.as_deref()), (Some(BLUE), Some(RED)));

        // Deleting the look in use puts the next one in use.
        h.click_widget("Delete look");
        let mara = &h.app.doc.cast[0];
        assert_eq!((mara.looks.len(), mara.look().label.as_str()), (1, "old"));
    }

    const BLUE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 60 85\"><circle cx=\"30\" cy=\"40\" r=\"20\" fill=\"#36c\"/></svg>";
    const RED: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 60 85\"><circle cx=\"30\" cy=\"40\" r=\"20\" fill=\"#c33\"/></svg>";

    impl Harness {
        /// Frames until the page shown has its scene's drawing behind it (rendered on a thread).
        fn scene_shown(&mut self) -> Option<backdrop::DrawingKey> {
            for _ in 0..200 {
                self.frames(1, vec![], Modifiers::NONE);
                let want = self.app.scene_here().map(|s| (s.id, s.shown));
                if self.app.pos == self.app.target as f32 && self.app.shown_scene() == want {
                    return want;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the scene of page {} never showed", self.app.target);
        }

        /// Save the document and open it again in a new window.
        fn reopened(&mut self, name: &str) -> Harness {
            let dir = std::env::temp_dir().join(format!("caprice-scene-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("story.caprice");
            std::fs::write(&path, serde_json::to_string(&self.app.doc_file()).unwrap()).unwrap();
            let mut other = Harness::new();
            other.frames(3, vec![], Modifiers::NONE);
            let ctx = other.ctx.clone();
            other.app.open_path(&ctx, path);
            std::fs::remove_dir_all(dir).unwrap();
            other
        }
    }

    /// Twelve paragraphs over several pages, the caret at the start.
    fn paragraphs_over_pages(h: &mut Harness) {
        h.frames(3, vec![], Modifiers::NONE);
        let para = "It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(20);
        h.type_text(&format!("{para}\n").repeat(12));
        assert!(h.app.doc.pages() >= 4, "pages: {}", h.app.doc.pages());
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 0, false);
        h.frames(120, vec![], Modifiers::NONE);
    }

    /// Where paragraph `k` (from 0) starts.
    fn para_at(h: &Harness, k: usize) -> usize {
        if k == 0 {
            return 0;
        }
        h.app.doc.flow.text.chars().enumerate().filter(|&(_, c)| c == '\n').nth(k - 1).unwrap().0 + 1
    }

    #[test]
    fn the_picture_follows_the_caret_from_one_part_of_the_story_to_the_next() {
        let mut h = Harness::new();
        paragraphs_over_pages(&mut h);
        let ctx = h.ctx.clone();
        // A paragraph that begins partway down a page, so its scene starts there.
        let k = (2..12).find(|&k| {
            let p = para_at(&h, k);
            p > h.app.doc.spans[h.app.doc.page_of(p)].start + 200
        });
        let late = para_at(&h, k.unwrap());
        let page = h.app.doc.page_of(late);
        h.app.fake_painting(5, BLUE); // painted in the first paragraph
        h.frames(2, vec![], Modifiers::NONE);
        h.app.fake_painting(late, RED);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.scenes.len(), 2, "the first scene is kept, not replaced");
        let (blue, red) = (h.app.doc.scenes[0].id, h.app.doc.scenes[1].id);
        assert_eq!(h.app.doc.scenes[1].at, late, "pinned to its paragraph's start");

        h.app.set_caret(&ctx, 0, false);
        assert_eq!(h.scene_shown(), Some((blue, 0)));
        // On the same page, just before the red scene's paragraph, and then in it.
        h.app.set_caret(&ctx, late - 2, false);
        assert_eq!((h.scene_shown(), h.app.target), (Some((blue, 0)), page));
        h.key(Key::ArrowRight, Modifiers::NONE);
        h.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!((h.scene_shown(), h.app.target), (Some((red, 0)), page), "the caret moved into the red part");
        h.key(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!(h.scene_shown(), Some((blue, 0)), "and back out of it");
        // Every page after shows red, until the end.
        h.app.go_to_page(&ctx, h.app.last());
        assert_eq!(h.scene_shown(), Some((red, 0)));
        // Hidden, the scene before shows in its place.
        h.app.doc.scenes[1].hidden = true;
        assert_eq!(h.scene_shown(), Some((blue, 0)));
    }

    #[test]
    fn turning_back_to_the_caret_finds_its_picture_as_it_was_left() {
        let mut h = Harness::new();
        paragraphs_over_pages(&mut h);
        let ctx = h.ctx.clone();
        // The only scene begins partway down a page, so the page's top has none.
        let k = (2..12).find(|&k| {
            let p = para_at(&h, k);
            p > h.app.doc.spans[h.app.doc.page_of(p)].start + 200 && h.app.doc.page_of(p) + 2 <= h.app.last()
        });
        let late = para_at(&h, k.unwrap());
        let page = h.app.doc.page_of(late);
        h.app.fake_painting(late, RED);
        h.frames(2, vec![], Modifiers::NONE);
        let red = h.app.doc.scenes[0].id;
        h.app.set_caret(&ctx, late + 5, false);
        assert_eq!((h.scene_shown(), h.app.target), (Some((red, 0)), page));
        h.frames(200, vec![], Modifiers::NONE);

        h.key(Key::PageDown, Modifiers::NONE);
        h.key(Key::PageDown, Modifiers::NONE);
        assert_eq!(h.shown(), page + 2);
        h.key(Key::PageUp, Modifiers::NONE);
        h.key(Key::PageUp, Modifiers::NONE);
        assert_eq!(h.shown(), page);
        assert_eq!(h.app.shown_scene(), Some((red, 0)));
        assert!(!h.app.scene_fading(), "the picture is there at once, not fading in from blank paper");
    }

    #[test]
    fn painting_a_paragraph_again_adds_a_version_and_keeps_the_others() {
        let mut h = Harness::new();
        paragraphs_over_pages(&mut h);
        let p = para_at(&h, 1);
        h.app.fake_painting(p + 3, BLUE);
        h.frames(2, vec![], Modifiers::NONE);
        h.app.fake_painting(p + 40, RED);
        h.frames(2, vec![], Modifiers::NONE);
        let s = &h.app.doc.scenes;
        assert_eq!(s.len(), 1, "one scene per paragraph");
        assert_eq!((s[0].at, s[0].versions.len(), s[0].shown), (p, 2, 1), "the new version shows");
        assert_eq!(s[0].versions[0], BLUE);
        // The list of scenes shows it.
        let id = s[0].id;
        h.app.backdrop.list = true;
        for _ in 0..100 {
            h.frames(1, vec![], Modifiers::NONE);
            if h.app.has_thumb_of((id, 1)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(h.app.has_thumb_of((id, 1)), "its small picture is in the list");
        h.app.doc.scenes[0].shown = 0;
        let other = h.reopened("versions");
        let s = &other.app.doc.scenes;
        assert_eq!((s.len(), s[0].at, s[0].versions.len(), s[0].shown), (1, p, 2, 0), "versions and the one shown are saved");
    }

    #[test]
    fn the_picture_on_the_page_shown_beats_its_wings_and_drifts_its_clouds_until_told_to_stand_still() {
        let mut h = Harness::new();
        h.type_text("Night fell over the village, and something flew over it.");
        h.app.fake_painting(0, motion::NIGHT);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.scene_shown().is_some());
        let parts = h.app.shown_parts();
        let part = |m: fn(&motion::Motion) -> bool| parts.iter().find(|(p, _)| m(p)).unwrap().1;
        let (wing, cloud) = (part(|m| matches!(m, motion::Motion::Wing { .. })), part(|m| *m == motion::Motion::Drift));
        // Where a part is drawn: the corners of its mesh.
        let at = |h: &Harness, texture| -> Vec<egui::Pos2> {
            h.painted.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.texture_id == texture => Some(m.vertices.iter().map(|v| v.pos).collect()),
                _ => None,
            }).expect("the part is drawn")
        };
        // The writing paused long enough for the picture to move.
        h.wait(45.0);
        let before = (at(&h, wing), at(&h, cloud));
        h.wait(0.3);
        assert_ne!(at(&h, wing), before.0, "the wing beats");
        assert_ne!(at(&h, cloud), before.1, "the cloud drifts");

        h.app.backdrop.moving = false;
        h.frames(1, vec![], Modifiers::NONE);
        let still = (at(&h, wing), at(&h, cloud));
        h.wait(0.3);
        assert_eq!((at(&h, wing), at(&h, cloud)), still, "told to, the picture stands still");
        let other = h.reopened("still");
        assert!(!other.app.backdrop.moving, "and does so when the story opens again");
    }

    #[test]
    fn the_picture_rests_while_writing_and_starts_moving_slowly_half_a_minute_after() {
        let mut h = Harness::new();
        h.type_text("Night fell over the village, and something flew over it.");
        h.app.fake_painting(0, motion::NIGHT);
        h.frames(2, vec![], Modifiers::NONE);
        let parts = h.app.shown_parts();
        let cloud = parts.iter().find(|(p, _)| *p == motion::Motion::Drift).unwrap().1;
        let at = |h: &Harness| -> Vec<egui::Pos2> {
            h.painted.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.texture_id == cloud => Some(m.vertices.iter().map(|v| v.pos).collect()),
                _ => None,
            }).expect("the cloud is drawn")
        };
        // Moving at first: the story was only opened, not written in.
        h.wait(45.0);
        assert_eq!(h.app.backdrop.pace, 1.0);

        // Writing again, it slows to a stop over five seconds, and stays still.
        h.type_text(" A shadow.");
        assert!(h.app.backdrop.pace > 0.9, "slowing, not stopped dead");
        h.frames(150, vec![], Modifiers::NONE);
        let slowing = h.app.backdrop.pace;
        assert!(slowing > 0.3 && slowing < 0.7, "half way there: {slowing}");
        h.frames(160, vec![], Modifiers::NONE);
        assert_eq!(h.app.backdrop.pace, 0.0);
        let resting = at(&h);
        // Each wait is a second and two frames: 29 s after the edit.
        for _ in 0..23 {
            h.wait(1.0);
        }
        // Still to the eye (the view may settle by a hair after the edit).
        let moved = |h: &Harness| at(h).iter().zip(&resting).map(|(p, q)| p.distance(*q)).fold(0.0, f32::max);
        assert!(moved(&h) < 0.01, "still for half a minute after the last edit: {}", moved(&h));

        // Then it begins again, gaining speed over ten seconds.
        for _ in 0..2 {
            h.wait(1.0);
        }
        let waking = h.app.backdrop.pace;
        assert!(waking > 0.0 && waking < 0.2, "{waking}");
        for _ in 0..5 {
            h.wait(1.0);
        }
        assert!(moved(&h) > 0.01, "moving again");
        assert!(h.app.backdrop.pace > waking && h.app.backdrop.pace < 1.0, "faster, not yet full speed");
        for _ in 0..5 {
            h.wait(1.0);
        }
        assert_eq!(h.app.backdrop.pace, 1.0, "full speed ten seconds on");
    }

    #[test]
    fn scenes_stay_with_their_paragraph_through_edits_and_saving() {
        let mut h = Harness::new();
        paragraphs_over_pages(&mut h);
        let p = para_at(&h, 3);
        h.app.fake_painting(p, BLUE);
        h.frames(2, vec![], Modifiers::NONE);
        // Typed before it, and right at its start: it still starts the paragraph.
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 0, false);
        h.type_text("Prologue. ");
        h.app.set_caret(&ctx, para_at(&h, 3), false);
        h.type_text("Then ");
        assert_eq!(h.app.doc.scenes[0].at, para_at(&h, 3));
        assert!(h.app.doc.flow.text[h.app.doc.char_to_byte(para_at(&h, 3))..].starts_with("Then "));
        let at = h.app.doc.scenes[0].at;
        let mut other = h.reopened("edits");
        assert_eq!(other.app.doc.scenes[0].at, at);
        assert_eq!(other.app.doc.scene_at(at).map(|s| s.at), Some(at), "it shows from its paragraph on");
        // Its paragraph deleted, it stays where the text was.
        let (a, b) = (para_at(&other, 2), para_at(&other, 4));
        let ctx = other.ctx.clone();
        other.app.replace_range(&ctx, a, b, "");
        assert_eq!(other.app.doc.scenes[0].at, a);
    }

    #[test]
    fn a_scene_still_being_painted_is_not_saved_and_goes_if_stopped() {
        let mut h = Harness::new();
        paragraphs_over_pages(&mut h);
        let _tx = h.app.fake_painting_under_way(10);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.scenes.len(), 1);
        assert!(h.reopened("unpainted").app.doc.scenes.is_empty(), "nothing to save yet");
        drop(_tx); // stopped: the painting never comes
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.doc.scenes.is_empty());
    }

    #[test]
    fn an_older_files_one_scene_opens_pinned_to_the_start_of_the_story() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("A storm at sea.");
        let old = backdrop::SceneFile { svg: Some(BLUE.into()), description: "A ship in a storm".into(), hidden: false, still: false };
        let mut json = serde_json::to_value(fileio::DocFile::from_doc(&h.app.doc)).unwrap();
        json["scene"] = serde_json::to_value(&old).unwrap();
        let dir = std::env::temp_dir().join(format!("caprice-scene-test-{}-old", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("story.caprice");
        std::fs::write(&path, json.to_string()).unwrap();

        let mut other = Harness::new();
        other.frames(3, vec![], Modifiers::NONE);
        let ctx = other.ctx.clone();
        other.app.open_path(&ctx, path.clone());
        let s = &other.app.doc.scenes;
        assert_eq!((s.len(), s[0].at, s[0].versions.clone()), (1, 0, vec![BLUE.to_owned()]));
        assert_eq!(other.app.backdrop.description, "A ship in a storm");
        assert!(other.scene_shown().is_some());
        assert!(!other.app.unsaved(), "opening an old file is no change");

        // Saved again, it is a scene like any other, and the description stays.
        let again = other.reopened("old-again");
        assert_eq!(again.app.doc.scenes.len(), 1);
        assert_eq!(again.app.backdrop.to_file().map(|f| (f.svg, f.description)), Some((None, "A ship in a storm".into())));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn on_a_phone_the_question_before_leaving_and_the_windows_show_whole() {
        let mut h = Harness::new();
        (h.width, h.height) = (412.0, 800.0);
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Draft");
        h.key(Key::O, Modifiers::COMMAND);
        assert_eq!(h.app.leaving, Some(fileio::Leaving::Open));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(h.width, h.height));
        for button in ["Save\u{2026}", "Don\u{2019}t save", "Cancel"] {
            let r = h.widget_rect(button).unwrap_or_else(|| panic!("no {button:?}"));
            assert!(screen.contains_rect(r), "{button:?} at {r:?}");
        }
        h.key(Key::Escape, Modifiers::NONE);

        // A window wider than a phone, as Story notes were: inside the screen, a gutter either side.
        h.app.story_notes_open = true;
        h.frames(5, vec![], Modifiers::NONE);
        let r = h.ctx.memory(|m| m.area_rect(egui::Id::new("story_notes"))).expect("the window is up");
        assert!(r.left() >= 4.0 && r.right() <= h.width - 4.0, "the window at {r:?}");
    }

    #[test]
    fn opening_with_unsaved_changes_asks_first() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        assert!(!h.app.unsaved(), "a fresh document has nothing to save");
        h.type_text("Draft");
        assert!(h.app.unsaved());

        h.key(Key::O, Modifiers::COMMAND);
        assert_eq!(h.app.leaving, Some(fileio::Leaving::Open), "asks instead of opening");
        assert!(h.app.dialog.is_none(), "no file dialog yet");
        h.type_text("x");
        assert_eq!(h.text(), "Draft", "the page takes no typing while asking");
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.app.leaving, None, "Escape cancels");

        // With the keyboard on "Don't save", Enter doesn't save: it closes without saving.
        h.app.leaving = Some(fileio::Leaving::Close);
        h.frames(2, vec![], Modifiers::NONE);
        h.key(Key::Tab, Modifiers::NONE);
        h.key(Key::Tab, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(h.app.leaving, None);
        assert!(h.app.may_close && h.app.path.is_none() && h.app.dialog.is_none(), "closed without saving");
        h.app.may_close = false;

        let dir = std::env::temp_dir().join(format!("caprice-unsaved-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        h.app.save_to(dir.join("draft.caprice"));
        assert!(!h.app.unsaved(), "saved");
        h.frames(90, vec![], Modifiers::NONE); // a pause, so the next edit undoes on its own
        h.type_text("!");
        assert!(h.app.unsaved(), "changed again");
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.text(), "Draft");
        assert!(!h.app.unsaved(), "undone back to what is saved");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn arrows_selection_and_replacing_text() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("hello world");
        h.key(Key::Home, Modifiers::NONE);
        assert_eq!(h.app.caret, 0);
        h.key(Key::ArrowRight, Modifiers::COMMAND); // next word
        assert_eq!(h.app.caret, 6, "after 'hello '");
        for _ in 0..5 {
            h.shift(Key::ArrowRight);
        }
        assert_eq!(h.app.selection(), (6, 11));
        h.type_text("there");
        assert_eq!(h.text(), "hello there");
        h.key(Key::Backspace, Modifiers::COMMAND); // delete the word before the caret
        assert_eq!(h.text(), "hello ");
        h.key(Key::ArrowLeft, Modifiers::NONE);
        h.key(Key::Delete, Modifiers::NONE);
        assert_eq!(h.text(), "hello");
        h.key(Key::A, Modifiers::COMMAND);
        assert_eq!(h.app.selection(), (0, 5));
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "");
    }

    #[test]
    fn enter_splits_paragraphs_and_keeps_their_format() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("title");
        h.key(Key::E, Modifiers::COMMAND); // center
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("next");
        assert_eq!(h.text(), "title\nnext");
        let attrs = |h: &Harness, c| h.app.doc.para_attrs_at(c);
        assert_eq!(attrs(&h, 0).align, model::Align::Center);
        assert_eq!(attrs(&h, 8).align, model::Align::Center, "the new paragraph inherits the format");
        h.key(Key::L, Modifiers::COMMAND);
        assert_eq!(attrs(&h, 8).align, model::Align::Left);
        assert_eq!(attrs(&h, 0).align, model::Align::Center, "only the paragraph with the caret changes");
        // Backspace at the start of the second paragraph joins them; the merged paragraph keeps the first's format.
        h.key(Key::Home, Modifiers::NONE);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "titlenext");
        assert_eq!(attrs(&h, 0).align, model::Align::Center);
        // And all of it can be undone, restoring both paragraphs' formats.
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.text(), "title\nnext");
        assert_eq!(attrs(&h, 0).align, model::Align::Center);
        assert_eq!(attrs(&h, 8).align, model::Align::Left);
    }

    #[test]
    fn lists_start_continue_and_end_with_enter() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT); // bullets on
        h.type_text("one");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("two");
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::Bullet);
        assert_eq!(h.app.doc.para_attrs_at(5).list, model::ListKind::Bullet, "Enter continues the list");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE); // Enter on an empty item ends the list
        assert_eq!(h.text(), "one\ntwo\n");
        let last = h.app.caret;
        assert_eq!(h.app.doc.para_attrs_at(last).list, model::ListKind::None);
        h.type_text("plain");
        assert_eq!(h.text(), "one\ntwo\nplain");
        // Backspace at the start of a list item first removes the bullet, then joins.
        h.key(Key::ArrowUp, Modifiers::NONE);
        h.key(Key::Home, Modifiers::NONE);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "one\ntwo\nplain");
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).list, model::ListKind::None);
    }

    #[test]
    fn backspacing_onto_a_list_item_or_title_keeps_its_format() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        // Bullet list, ended with Enter twice, then Backspace back up onto the last bullet.
        h.key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
        h.type_text("Welcome");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Basics");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE); // empty plain line below the list
        assert_eq!(h.text(), "Welcome\nBasics\n");
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).list, model::ListKind::None);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "Welcome\nBasics");
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).list, model::ListKind::Bullet, "the bullet stays");
        assert_eq!(h.app.caret, "Welcome\nBasics".len());
        // Undo brings back the plain line below; redo joins again with the caret at the join.
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.text(), "Welcome\nBasics\n");
        assert_eq!(h.app.doc.para_attrs_at(8).list, model::ListKind::Bullet);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).list, model::ListKind::None);
        h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(h.text(), "Welcome\nBasics");
        assert_eq!(h.app.doc.para_attrs_at(8).list, model::ListKind::Bullet);
        assert_eq!(h.app.caret, "Welcome\nBasics".len());

        // Forward Delete from the end of a bullet item pulls the plain line below into the bullet.
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(" more");
        h.key(Key::ArrowUp, Modifiers::NONE);
        h.key(Key::End, Modifiers::NONE);
        h.key(Key::Delete, Modifiers::NONE);
        assert_eq!(h.text(), "Welcome\nBasics more");
        assert_eq!(h.app.doc.para_attrs_at(8).list, model::ListKind::Bullet);

        // Chapter title + Enter (plain body line) + Backspace keeps the chapter title.
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.type_text("Rust or RIP");
        h.pick_style("Chapter");
        h.key(Key::Enter, Modifiers::NONE);
        assert!(!h.app.doc.para_attrs_at(h.app.caret).is_chapter_title());
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "Rust or RIP");
        assert!(h.app.doc.para_attrs_at(0).is_chapter_title(), "backspacing from the line below keeps the title");

        // Deleting an empty plain line above a chapter title leaves the title alone.
        h.key(Key::Home, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::ArrowUp, Modifiers::NONE);
        h.app.set_para(&ctx, |p| p.set_chapter_title(false));
        assert!(!h.app.doc.para_attrs_at(0).is_chapter_title());
        assert!(h.app.doc.para_attrs_at(1).is_chapter_title());
        h.key(Key::ArrowDown, Modifiers::NONE);
        h.key(Key::Home, Modifiers::NONE);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "Rust or RIP");
        assert!(h.app.doc.para_attrs_at(0).is_chapter_title(), "deleting a blank line above keeps the title");

        // Numbered list: Backspace from the empty plain line keeps numbering; selecting and deleting
        // a whole list item above plain text leaves the plain text plain.
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.app.set_para(&ctx, |p| *p = model::ParaAttrs { list: model::ListKind::Numbered, ..Default::default() });
        h.type_text("First");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE); // empty plain line below numbered item
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "First");
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::Numbered, "numbered item stays numbered");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("plain");
        h.app.anchor = 0;
        h.app.set_caret(&ctx, 6, true); // select "First\n"
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.text(), "plain");
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::None, "deleting the whole list item leaves plain text plain");

        // Joining a long plain paragraph onto a bullet item matches full pagination (R3).
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.app.set_para(&ctx, |p| *p = model::ParaAttrs::default());
        h.key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
        h.type_text("Start ");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE);
        let at_plain = h.app.caret;
        h.type_text(&"A long paragraph that runs onto the next page. ".repeat(90));
        h.app.set_caret(&ctx, at_plain, false);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::Bullet);
        let inc: Vec<usize> = h.app.doc.spans.iter().map(|s| s.start).collect();
        let typing = h.app.typing.clone();
        h.app.doc.full_paginate(&ctx, &typing);
        assert_eq!(inc, h.app.doc.spans.iter().map(|s| s.start).collect::<Vec<_>>());
    }

    #[test]
    fn headings_and_subheadings_style_sections_without_starting_chapters() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Book Title");
        h.pick_style("Title");
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Title);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).align, model::Align::Left);
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Body, "Enter after Title drops to Normal text");
        h.type_text("A short subtitle");
        h.pick_style("Subtitle");
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Subtitle);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Rust or RIP");
        h.pick_style("Chapter");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Topics:");
        h.pick_style("Heading 1");
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Heading);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).align, model::Align::Left);
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Body, "Enter after Heading 1 drops to Normal text");
        h.type_text("Easy:");
        h.key(Key::Num2, Modifiers::COMMAND | Modifiers::ALT);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Subheading);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Details:");
        h.key(Key::Num3, Modifiers::COMMAND | Modifiers::ALT);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Heading3);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Closures");
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).kind, model::ParaKind::Body);

        // Only Chapter starts a chapter in the contents; Title, Subtitle and Heading 1-3 do not.
        let titles: Vec<String> = h.app.doc.chapters(false).into_iter().map(|e| e.title).collect();
        assert_eq!(titles, ["Rust or RIP"]);

        // Visual hierarchy: Title > Chapter > Heading 1 > Heading 2 > Heading 3 > Normal text,
        // Subtitle sits between Heading 1 and Heading 2, and section headings get breathing room above them.
        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        assert!(layout.paras[0].height > layout.paras[2].height, "Title > Chapter");
        assert!(layout.paras[2].height > layout.paras[3].height, "Chapter > Heading 1");
        assert!(layout.paras[3].height > layout.paras[1].height, "Heading 1 > Subtitle");
        assert!(layout.paras[3].height > layout.paras[4].height, "Heading 1 > Heading 2");
        assert!(layout.paras[4].height > layout.paras[5].height, "Heading 2 > Heading 3");
        assert!(layout.paras[5].height > layout.paras[6].height, "Heading 3 > Normal text");
        let gap_h1 = layout.paras[3].y - (layout.paras[2].y + layout.paras[2].height);
        let gap_h2 = layout.paras[4].y - (layout.paras[3].y + layout.paras[3].height);
        let gap_h3 = layout.paras[5].y - (layout.paras[4].y + layout.paras[4].height);
        assert!(gap_h1 > gap_h2 && gap_h2 > gap_h3 && gap_h3 > 2.0, "gaps: {gap_h1}, {gap_h2}, {gap_h3}");

        // Subtitle and Heading 3 render with muted grey ink when no explicit character colour is set.
        let para_color = |i: usize| layout.paras[i].galley.job.sections[0].format.color;
        assert_eq!(para_color(1), egui::Color32::from_rgb(102, 102, 102));
        assert_eq!(para_color(5), egui::Color32::from_rgb(67, 67, 67));
        assert_eq!(para_color(0), theme::INK);

        // Zoom invariance (R4) and incremental == full pagination (R3).
        let at_one = layout.height;
        for sc in [0.85f32, 1.25] {
            let scaled = h.app.doc.layout_page(&ctx, 0, sc, &[]).height / sc;
            assert!((scaled - at_one).abs() < 0.05, "zoom {sc}: {scaled} vs {at_one}");
        }
        let inc: Vec<usize> = h.app.doc.spans.iter().map(|s| s.start).collect();
        let typing = h.app.typing.clone();
        h.app.doc.full_paginate(&ctx, &typing);
        assert_eq!(inc, h.app.doc.spans.iter().map(|s| s.start).collect::<Vec<_>>());
    }

    #[test]
    fn the_paragraph_style_menu_keeps_every_choice_readable_and_aligned() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Reef, 1.0);
        h.click_widget("Paragraph style");
        h.frames(20, vec![], Modifiers::NONE);
        let pal = theme::Theme::Reef.palette();
        // Find each choice's painted text inside the open popup (below the toolbar).
        let label_in_menu = |name: &str| {
            h.painted
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.job.text == name && t.pos.y > 50.0 => {
                        let color = t.galley.job.sections.first().map(|s| s.format.color).filter(|&c| c != egui::Color32::PLACEHOLDER).unwrap_or(t.override_text_color.unwrap_or(t.fallback_color));
                        Some((t.visual_bounding_rect(), color))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no painted {name:?} in style menu"))
        };
        let (body_r, body_c) = label_in_menu("Normal text");
        let (title_r, _) = label_in_menu("Title");
        let (sub_r, _) = label_in_menu("Subtitle");
        let (h1_r, _) = label_in_menu("Heading 1");
        let (h2_r, _) = label_in_menu("Heading 2");
        let (h3_r, _) = label_in_menu("Heading 3");
        let (chap_r, _) = label_in_menu("Chapter");
        // The selected choice ("Normal text") must have an accent fill behind its light `on_accent` text.
        let has_accent_bg = h.painted.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => r.fill == pal.accent && r.rect.contains(body_r.center()),
            _ => false,
        });
        assert!(has_accent_bg || body_c == pal.text, "selected Normal text {body_c:?} has no contrasting fill behind it");
        // All seven choices are left-aligned together in descending menu order.
        let mut prev_y = body_r.center().y;
        for (name, r) in [("Title", title_r), ("Subtitle", sub_r), ("Heading 1", h1_r), ("Heading 2", h2_r), ("Heading 3", h3_r), ("Chapter", chap_r)] {
            assert!((r.left() - body_r.left()).abs() < 2.0, "{name} left {} != Normal text left {}", r.left(), body_r.left());
            assert!(r.center().y > prev_y, "{name} should appear below the previous choice");
            prev_y = r.center().y;
        }
        assert!(h.missing_glyphs().is_empty(), "no missing glyphs in style menu: {:?}", h.missing_glyphs());
    }

    #[test]
    fn paragraph_space_before_and_after_toggle_and_paginate_consistently() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("One\nTwo\nThree");
        let two = h.text().find("Two").unwrap();
        h.app.set_caret(&ctx, two, false);
        let base_layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let base_before = base_layout.paras[1].y - (base_layout.paras[0].y + base_layout.paras[0].height);
        let base_after = base_layout.paras[2].y - (base_layout.paras[1].y + base_layout.paras[1].height);

        // Add space before paragraph via the spacing dropdown.
        h.click_widget("Alignment and line spacing");
        h.click_widget("Add space before paragraph");
        assert_eq!(h.app.doc.para_attrs_at(two).space_before, Some(model::DEFAULT_PARA_SPACE));

        // Reopen: the label toggled to "Remove space before paragraph"; also add space after.
        h.click_widget("Alignment and line spacing");
        assert!(h.widget_rect("Remove space before paragraph").is_some(), "menu toggles to Remove");
        h.click_widget("Add space after paragraph");
        assert_eq!(h.app.doc.para_attrs_at(two).space_after, model::DEFAULT_PARA_SPACE);

        let spaced = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let gap_before = spaced.paras[1].y - (spaced.paras[0].y + spaced.paras[0].height);
        let gap_after = spaced.paras[2].y - (spaced.paras[1].y + spaced.paras[1].height);
        assert!((gap_before - base_before - model::DEFAULT_PARA_SPACE).abs() < 0.2, "before {gap_before} vs {base_before}");
        assert!((gap_after - base_after - model::DEFAULT_PARA_SPACE).abs() < 0.2, "after {gap_after} vs {base_after}");

        // Zoom invariance (R4) and incremental == full pagination (R3).
        for sc in [0.85f32, 1.35] {
            let scaled = h.app.doc.layout_page(&ctx, 0, sc, &[]).height / sc;
            assert!((scaled - spaced.height).abs() < 0.05, "zoom {sc}: {scaled} vs {}", spaced.height);
        }
        let inc: Vec<usize> = h.app.doc.spans.iter().map(|s| s.start).collect();
        let typing = h.app.typing.clone();
        h.app.doc.full_paginate(&ctx, &typing);
        assert_eq!(inc, h.app.doc.spans.iter().map(|s| s.start).collect::<Vec<_>>());

        // Remove both via the toggled menu items.
        h.click_widget("Alignment and line spacing");
        h.click_widget("Remove space before paragraph");
        h.time += 2.0;
        h.click_widget("Alignment and line spacing");
        h.click_widget("Remove space after paragraph");
        assert_eq!(h.app.doc.para_attrs_at(two).space_before, None);
        assert_eq!(h.app.doc.para_attrs_at(two).space_after, 0.0);

        // Undo brings space after back (and puts the caret after the restyled paragraph).
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.app.doc.para_attrs_at(two).space_after, model::DEFAULT_PARA_SPACE);

        // On a Heading 1 (which has built-in space before), "Remove space before paragraph" removes its gap.
        h.app.set_caret(&ctx, two, false);
        h.pick_style("Heading 1");
        h.click_widget("Alignment and line spacing");
        h.click_widget("Remove space before paragraph");
        assert_eq!(h.app.doc.para_attrs_at(two).space_before, Some(0.0));
        let heading_no_gap = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let h_gap = heading_no_gap.paras[1].y - (heading_no_gap.paras[0].y + heading_no_gap.paras[0].height);
        assert!(h_gap.abs() < 0.2, "heading space before removed: {h_gap}");
    }

    #[test]
    fn custom_spacing_dialog_applies_line_and_paragraph_spacing_and_keeps_its_size() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("First\nSecond");
        let second = h.text().find("Second").unwrap();
        h.app.set_caret(&ctx, second, false);

        h.click_widget("Alignment and line spacing");
        h.click_widget("Custom spacing");
        assert!(h.app.custom_spacing.is_some());
        h.frames(3, vec![], Modifiers::NONE);
        let apply_rect_before = h.widget_rect("Apply").expect("Apply button in custom spacing modal");
        h.frames(20, vec![], Modifiers::NONE);
        let apply_rect_after = h.widget_rect("Apply").expect("Apply button still there");
        assert!((apply_rect_before.bottom() - apply_rect_after.bottom()).abs() < 1.0, "modal does not grow over frames (R11)");
        assert!(h.missing_glyphs().is_empty(), "no missing glyphs in custom spacing modal: {:?}", h.missing_glyphs());

        // Set exact line, before and after spacing, and apply via Enter.
        let cs = h.app.custom_spacing.as_mut().unwrap();
        cs.line = "1.75".into();
        cs.before = "14".into();
        cs.after = "8".into();
        h.key(Key::Enter, Modifiers::NONE);
        assert!(h.app.custom_spacing.is_none());
        let p = h.app.doc.para_attrs_at(second);
        assert!((p.spacing - 1.75).abs() < 0.001);
        assert_eq!(p.space_before, Some(14.0));
        assert_eq!(p.space_after, 8.0);
        assert_eq!(h.text(), "First\nSecond", "modal input never leaks into the story");

        // Reopen: pre-filled with the paragraph's current values; invalid input blocks Apply; Esc cancels.
        h.click_widget("Alignment and line spacing");
        h.click_widget("Custom spacing");
        let cs = h.app.custom_spacing.as_mut().unwrap();
        assert_eq!((cs.line.as_str(), cs.before.as_str(), cs.after.as_str()), ("1.75", "14", "8"));
        cs.line = "0.1".into();
        h.key(Key::Enter, Modifiers::NONE);
        assert!(h.app.custom_spacing.is_some(), "invalid spacing does not apply");
        h.key(Key::Escape, Modifiers::NONE);
        assert!(h.app.custom_spacing.is_none(), "Escape closes modal");
        assert!((h.app.doc.para_attrs_at(second).spacing - 1.75).abs() < 0.001);
    }

    #[test]
    fn nested_lists_indent_with_tab_and_outdent_with_shift_tab_or_enter() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
        h.type_text("Easy");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Tab, Modifiers::NONE); // indent nested bullet
        h.type_text("Macros");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Tab, Modifiers::NONE); // level 2 bullet
        h.type_text("Attributes");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Enter, Modifiers::NONE); // empty level 2 -> outdents to level 1
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).indent, 1);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).list, model::ListKind::Bullet);
        h.type_text("Slices");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Tab, Modifiers::SHIFT); // Shift+Tab outdents to level 0
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).indent, 0);
        h.type_text("Hard");

        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        assert!(matches!(layout.paras[0].marker, Some(layout::Marker::Text(_, _))));
        assert!(matches!(layout.paras[1].marker, Some(layout::Marker::HollowBullet { .. })));
        assert!(matches!(layout.paras[2].marker, Some(layout::Marker::SquareBullet { .. })));
        assert!(layout.paras[1].x > layout.paras[0].x && layout.paras[2].x > layout.paras[1].x);

        // Backspace at the start of a nested item first outdents, then removes the bullet.
        let slices = h.text().find("Slices").unwrap();
        h.app.set_caret(&ctx, slices, false);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(slices).indent, 0);
        assert_eq!(h.app.doc.para_attrs_at(slices).list, model::ListKind::Bullet);
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(slices).list, model::ListKind::None);

        // Nested numbered lists format 1., a., i. and restart sub-counts under each parent.
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.app.set_list(&ctx, model::ListKind::Numbered);
        h.type_text("First");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Tab, Modifiers::NONE);
        h.type_text("Sub A");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Sub B");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Tab, Modifiers::SHIFT);
        h.type_text("Second");
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::Tab, Modifiers::NONE);
        h.type_text("Sub A again");
        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let markers: Vec<String> = layout
            .paras
            .iter()
            .filter_map(|p| match &p.marker {
                Some(layout::Marker::Text(g, _)) => Some(g.job.text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(markers, ["1.", "a.", "b.", "2.", "a."]);
    }

    #[test]
    fn checklists_toggle_on_click_and_persist_in_files() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.set_list(&ctx, model::ListKind::Check);
        h.type_text("Setup");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Basics");
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::Check);
        assert_eq!(h.app.doc.para_attrs_at(6).list, model::ListKind::Check);

        // Click the first item's checkbox on screen.
        let page_rect = h.app.last_page_rect;
        let sc = h.app.scale_of(page_rect);
        let content = page_rect.min + h.app.doc.setup.margin_origin() * sc;
        let layout = h.app.page_layout(&ctx, 0, sc);
        let box_center = match layout.paras[0].marker {
            Some(layout::Marker::CheckBox { rect, checked }) => {
                assert!(!checked);
                content + rect.center().to_vec2() + egui::vec2(0.0, layout.paras[0].y)
            }
            _ => panic!("expected a checkbox marker"),
        };
        h.press_at(box_center, true);
        h.press_at(box_center, false);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::Checked, "clicking checks the box");
        assert_eq!(h.app.doc.para_attrs_at(6).list, model::ListKind::Check, "other items stay unchecked");

        // Enter on a checked item starts the new item unchecked.
        h.app.set_caret(&ctx, 5, false); // end of "Setup"
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::Checked);
        assert_eq!(h.app.doc.para_attrs_at(h.app.caret).list, model::ListKind::Check);
        h.type_text("Middle");

        // Save and reopen preserves headings, nested indents, and checked/unchecked boxes.
        let dir = test_dir("checklists-roundtrip");
        let path = dir.join("outline.caprice");
        h.app.save_to(path.clone());
        let mut reopened = Harness::new();
        reopened.frames(3, vec![], Modifiers::NONE);
        let rctx = reopened.ctx.clone();
        reopened.app.open_path(&rctx, path);
        assert_eq!(reopened.app.doc.para_attrs_at(0).list, model::ListKind::Checked);
        assert_eq!(reopened.app.doc.para_attrs_at(6).list, model::ListKind::Check);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn up_and_down_keep_the_column() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("first line here\nxx\nthird line here");
        // Caret is at the end of the third line (column 15). Up goes to the short line, up again returns to column 15.
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(h.app.caret, 15 + 1 + 2, "end of the short second line");
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(h.app.caret, 15, "back at the original column on the first line");
        h.key(Key::ArrowDown, Modifiers::NONE);
        h.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(h.app.caret, h.app.doc.total_chars() - 1, "end of the last line again");
    }

    #[test]
    fn clipboard_events_copy_cut_and_paste() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("abc def");
        h.key(Key::A, Modifiers::COMMAND);
        h.frames(1, vec![egui::Event::Cut], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "");
        h.frames(1, vec![egui::Event::Paste("one\r\ntwo\u{c}x".into())], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "one\ntwox", "carriage returns and page breaks do not get into the text");
    }

    #[test]
    fn copy_and_paste_keeps_the_formatting() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("plain ");
        h.key(Key::B, Modifiers::COMMAND);
        h.type_text("bold");
        h.key(Key::B, Modifiers::COMMAND);
        h.key(Key::E, Modifiers::COMMAND);
        h.key(Key::A, Modifiers::COMMAND);
        h.frames(1, vec![egui::Event::Copy], Modifiers::NONE);
        h.key(Key::End, Modifiers::COMMAND);
        h.type_text("\n");
        h.frames(1, vec![egui::Event::Paste("plain bold".into())], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "plain bold\nplain bold");
        let bold: String = h.text().chars().zip(&h.app.doc.flow.styles).filter(|(_, s)| s.bold).map(|(c, _)| c).collect();
        assert_eq!(bold, "boldbold", "the pasted copy is bold where the original was");
        assert_eq!(h.app.doc.para_attrs_at(12).align, model::Align::Center);
        // Text copied elsewhere is pasted plain, in the style typing would have.
        h.frames(1, vec![egui::Event::Paste(" other".into())], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.doc.flow.styles[h.text().len() - 5..h.text().len()].iter().all(|s| s.bold), "continues the bold before the caret");
    }

    #[test]
    fn a_copied_picture_is_pasted_as_a_picture_of_its_own() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("ab");
        h.app.insert_image_bytes(&ctx, images::test_png(20, 10, [1, 2, 3])).unwrap();
        h.frames(2, vec![], Modifiers::NONE);
        let pic = h.text().chars().position(|c| c == model::IMAGE_CHAR).unwrap();
        h.app.anchor = pic;
        h.app.set_caret(&ctx, pic + 1, true);
        h.frames(1, vec![egui::Event::Copy], Modifiers::NONE);
        h.app.set_caret(&ctx, 1, false);
        let pasted = h.app.clip.as_ref().unwrap().plain.clone();
        h.frames(1, vec![egui::Event::Paste(pasted)], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        let p = model::IMAGE_CHAR;
        assert_eq!(h.text(), format!("a\n{p}\nb\n{p}\n"));
        assert_eq!(h.app.doc.images.len(), 2);
        let ids: Vec<u32> = h.app.doc.flow.styles.iter().map(|s| s.image).filter(|&i| i != 0).collect();
        assert_eq!(ids, vec![2, 1], "the pasted picture is a copy with its own id");
    }

    /// The text of the letters for which `pick` holds, the runs apart by "|".
    fn letters_where(h: &Harness, pick: impl Fn(&model::Style) -> bool) -> String {
        let mut out = String::new();
        let mut last = false;
        for (c, st) in h.text().chars().zip(&h.app.doc.flow.styles) {
            let on = pick(st) && !model::is_terminator(c);
            if on && !last && !out.is_empty() {
                out.push('|');
            }
            if on {
                out.push(c);
            }
            last = on;
        }
        out
    }

    #[test]
    fn text_copied_from_word_is_pasted_with_its_chapter_titles_lists_and_bold() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(&format!("{}\n", "Opening words of the story. ".repeat(40)));
        let before = h.text();
        platform::put_html_on_clipboard("<h1>The Inn</h1><p>It was <b>late</b> and <i>red</i>.</p><ul><li>one</li><li>two</li></ul>");
        h.frames(1, vec![egui::Event::Paste("The Inn\n\nIt was late and red.\n\none\ntwo".into())], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), format!("{before}The Inn\nIt was late and red.\none\ntwo"));
        let titles: Vec<String> = h.app.doc.chapters(false).into_iter().map(|e| e.title).collect();
        assert_eq!(titles, ["The Inn"], "the heading is a chapter title");
        assert_eq!(letters_where(&h, |s| s.bold), "late", "bold where it was, and the title not made bold");
        assert_eq!(letters_where(&h, |s| s.italic), "red");
        let at = |w: &str| h.text().find(w).unwrap();
        assert_eq!(h.app.doc.para_attrs_at(at("one")).list, model::ListKind::Bullet);
        assert_eq!(h.app.doc.para_attrs_at(at("two")).list, model::ListKind::Bullet, "the last one too, a paragraph of its own");
        assert_eq!(h.app.doc.para_attrs_at(at("It was")).list, model::ListKind::None);
        assert!(h.app.doc.flow.styles.iter().all(|s| s.font == h.app.typing.font && s.size == h.app.typing.size), "in the story's own font");
        assert_eq!(h.app.caret, h.text().chars().count(), "the caret after what was pasted");
        // The pages are those the story would have from scratch.
        let shown: Vec<usize> = h.app.doc.spans.iter().map(|s| s.start).collect();
        let typing = h.app.typing.clone();
        h.app.doc.full_paginate(&ctx, &typing);
        assert_eq!(shown, h.app.doc.spans.iter().map(|s| s.start).collect::<Vec<_>>());
        // One undo takes the whole paste away.
        h.key(Key::Z, Modifiers::COMMAND);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), before);
        assert!(h.app.doc.chapters(false).is_empty());
        // The formatted text is for that paste only: the next paste of something else is plain.
        h.frames(1, vec![egui::Event::Paste("**plain**".into())], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), format!("{before}**plain**"));
    }

    #[test]
    fn pasted_paragraph_formatting_goes_only_onto_paragraphs_made_of_pasted_text() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Start end");
        h.app.set_caret(&ctx, 6, false);
        platform::put_html_on_clipboard("<h1>Title</h1><ul><li>item</li></ul>");
        h.frames(1, vec![egui::Event::Paste("Title\nitem".into())], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "Start Title\nitemend");
        assert!(h.app.doc.chapters(false).is_empty(), "the story's own words are not made a title");
        assert_eq!(h.app.doc.para_attrs_at(0).list, model::ListKind::None);
        assert_eq!(h.app.doc.para_attrs_at(12).list, model::ListKind::None, "nor an item");
        // An h1 pasted into an empty paragraph is a chapter title; an h2 is a section heading.
        h.key(Key::End, Modifiers::COMMAND);
        h.type_text("\n");
        platform::put_html_on_clipboard("<h1>Two</h1><h2>Sub</h2>");
        h.frames(1, vec![egui::Event::Paste("Two\nSub".into())], Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        let titles: Vec<String> = h.app.doc.chapters(false).into_iter().map(|e| e.title).collect();
        assert_eq!(titles, ["Two"]);
        assert_eq!(h.app.doc.para_attrs_at(h.text().find("Sub").unwrap()).kind, model::ParaKind::Heading);
    }

    #[test]
    fn paste_as_markdown_pastes_the_clipboards_text_with_its_formatting() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.paste_markdown(&ctx);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "", "nothing could be read");
        platform::put_text_on_clipboard("# Chapter One\n\nIt was **late**, *very* late.\n\n- a cat\n- a dog\n");
        h.app.paste_markdown(&ctx);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "Chapter One\nIt was late, very late.\na cat\na dog");
        let titles: Vec<String> = h.app.doc.chapters(false).into_iter().map(|e| e.title).collect();
        assert_eq!(titles, ["Chapter One"]);
        assert_eq!(letters_where(&h, |s| s.bold), "late");
        assert_eq!(letters_where(&h, |s| s.italic), "very");
        assert_eq!(h.app.doc.para_attrs_at(h.text().find("a dog").unwrap()).list, model::ListKind::Bullet);
    }

    #[test]
    fn clicking_places_the_caret_where_the_text_is() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("first line\nsecond line\nthird line");
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        let layout = h.app.page_layout(&ctx, 0, 1.0);
        // Click in the middle of the word "second" (char 17) on the second line.
        let target = layout.caret_rect(14, true);
        h.click_in_page(egui::vec2(target.left() + 1.0, target.center().y));
        assert_eq!(h.app.caret, 14, "start of 'second line' is char 11; x of char 14 hits 14");
        // A click below all the text goes to the end of the last line.
        h.click_in_page(egui::vec2(100.0, 500.0));
        assert_eq!(h.app.caret, h.app.doc.total_chars() - 1);
        // Shift-click extends the selection.
        let start = layout.caret_rect(0, true);
        h.click_in_page(egui::vec2(start.left() + 0.5, start.center().y));
        assert_eq!(h.app.caret, 0);
    }

    #[test]
    fn centered_text_is_hit_where_it_is_drawn() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("centered");
        h.key(Key::E, Modifiers::COMMAND);
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        let layout = h.app.page_layout(&ctx, 0, 1.0);
        let r = layout.caret_rect(4, true);
        assert!(r.left() > 100.0, "the text is in the middle of the writing width, not at its left edge: {r:?}");
        h.click_in_page(egui::vec2(r.left() + 0.5, r.center().y));
        assert_eq!(h.app.caret, 4);
    }

    #[test]
    fn typing_in_a_new_empty_page_and_page_break_semantics() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("page one");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(60, vec![], Modifiers::NONE);
        h.type_text("page two");
        assert_eq!(h.app.doc.pages(), 2);
        assert_eq!(h.app.doc.page_text(1), "page two\n");
        assert_eq!(h.text(), "page one\u{c}page two");
        h.key(Key::PageUp, Modifiers::NONE);
        assert_eq!(h.app.caret, 17, "turning pages leaves the caret");
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.pos.round() as usize, 0);
        h.key(Key::PageDown, Modifiers::NONE);
        assert_eq!(h.app.target, 1);
    }

    #[test]
    fn turning_pages_leaves_the_caret_where_it_is_until_typing_or_a_click() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 50, false);
        h.key(Key::PageDown, Modifiers::NONE);
        h.key(Key::PageDown, Modifiers::NONE);
        assert_eq!((h.shown(), h.app.caret), (2, 50), "the pages turn, the caret stays");
        // Typing goes in at the caret, and its page comes back.
        h.type_text("Q");
        assert_eq!(h.app.doc.char_at(50), Some('Q'));
        assert_eq!(h.shown(), 0);
        // Turned away again, a click puts the caret on the page shown.
        h.app.go_to_page(&ctx, 2);
        assert_eq!(h.shown(), 2);
        h.click_in_page(egui::vec2(50.0, 50.0));
        assert_eq!((h.shown(), h.app.doc.page_of(h.app.caret)), (2, 2));
        // Shift+Page Down still selects on to the next page's start.
        let from = h.app.caret;
        h.key(Key::PageDown, Modifiers::SHIFT);
        assert_eq!((h.shown(), h.app.selection()), (3, (from, h.app.doc.spans[3].start)));
    }

    #[test]
    fn character_styles_apply_to_the_selection_and_undo() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("make this bold");
        for _ in 0..4 {
            h.shift(Key::ArrowLeft);
        }
        h.key(Key::B, Modifiers::COMMAND);
        let styles = &h.app.doc.flow.styles;
        assert!(styles[10..14].iter().all(|s| s.bold));
        assert!(styles[0..10].iter().all(|s| !s.bold));
        h.key(Key::Z, Modifiers::COMMAND);
        assert!(h.app.doc.flow.styles.iter().all(|s| !s.bold));
    }

    // -------------------------------------------------------------- pictures

    #[test]
    fn inserting_a_picture_gives_it_a_paragraph_of_its_own() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("before after");
        for _ in 0..5 {
            h.key(Key::ArrowLeft, Modifiers::NONE);
        }
        let ctx = h.ctx.clone();
        h.app.insert_image_bytes(&ctx, images::test_png(200, 100, [10, 120, 200])).unwrap();
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.text(), format!("before \n{}\nafter", model::IMAGE_CHAR));
        assert_eq!(h.app.doc.images.len(), 1);
        // The picture's paragraph is as tall as the picture; the caret lands after it, in the rest of the text.
        let layout = h.app.page_layout(&ctx, 0, 1.0);
        assert_eq!(layout.paras.len(), 3);
        let pic = layout.paras[1].image.expect("the middle paragraph is the picture");
        assert!((pic.rect.width() - 150.0).abs() < 0.1, "200px at 96dpi is 150pt: {:?}", pic.rect);
        assert!((layout.paras[1].height - 75.0).abs() < 0.1);
        assert_eq!(h.app.caret, h.text().chars().count() - 5, "caret is at the start of 'after'");
        // Typing after a picture is text, not another picture. (Wait, so undo treats it as a separate step.)
        h.frames(90, vec![], Modifiers::NONE);
        h.type_text("X");
        h.frames(90, vec![], Modifiers::NONE);
        assert!(h.app.doc.flow.styles.iter().filter(|s| s.image != 0).count() == 1);
        // One Backspace chain removes the picture, and undo brings it back.
        h.key(Key::ArrowLeft, Modifiers::NONE);
        h.key(Key::Backspace, Modifiers::NONE); // joins 'after' to the picture's paragraph
        h.key(Key::Backspace, Modifiers::NONE); // deletes the picture
        assert!(!h.text().contains(model::IMAGE_CHAR));
        h.key(Key::Z, Modifiers::COMMAND);
        h.key(Key::Z, Modifiers::COMMAND);
        assert!(h.text().contains(model::IMAGE_CHAR), "undo restores the picture: {:?}", h.text());
    }

    #[test]
    fn clicking_a_picture_selects_it_and_it_can_be_resized() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.insert_image_bytes(&ctx, images::test_png(100, 100, [0, 0, 0])).unwrap();
        h.frames(3, vec![], Modifiers::NONE);
        let layout = h.app.page_layout(&ctx, 0, 1.0);
        let pic = layout.paras[0].image.unwrap().rect;
        h.click_in_page(pic.center().to_vec2());
        assert_eq!(h.app.selection(), (0, 1), "the picture's placeholder char is selected");
        assert!(h.app.selected_image().is_some());
        h.app.set_image_width_fraction(&ctx, 0.5);
        let half = h.app.doc.setup.content_size().x * 0.5;
        assert!((h.app.doc.images[0].width_pt - half).abs() < 0.1);
    }

    #[test]
    fn a_picture_that_does_not_fit_moves_to_the_next_page_as_a_whole() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        for _ in 0..40 {
            h.type_text("line\n");
        }
        h.app.insert_image_bytes(&ctx, images::test_png(300, 300, [0, 0, 0])).unwrap(); // 225pt tall
        h.frames(30, vec![], Modifiers::NONE);
        assert!(h.app.doc.pages() >= 2);
        let pic_page = h.app.doc.page_of(h.text().chars().position(|c| c == model::IMAGE_CHAR).unwrap());
        let layout = h.app.page_layout(&ctx, pic_page, 1.0);
        let pic = layout.paras.iter().find(|p| p.image.is_some()).expect("the picture is whole on its page");
        assert!(pic.y + pic.height <= h.app.doc.setup.content_size().y + 0.6);
    }

    #[test]
    fn pictures_survive_saving_and_loading() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        let png = images::test_png(64, 32, [5, 6, 7]);
        h.app.insert_image_bytes(&ctx, png.clone()).unwrap();
        let json = serde_json::to_string(&fileio::DocFile::from_doc(&h.app.doc)).unwrap();
        let back = serde_json::from_str::<fileio::DocFile>(&json).unwrap().into_doc();
        assert_eq!(back.images.len(), 1);
        assert_eq!(back.images[0].bytes, png);
        assert_eq!(back.images[0].px, (64, 32));
        assert_eq!(back.flow.text, h.app.doc.flow.text);
        assert_eq!(back.flow.styles, h.app.doc.flow.styles);
    }

    /// Writes a sample document with a picture, for looking at in the real app:
    /// `CAPRICE_SAMPLE_OUT=/some/file.caprice cargo test sample_caprice`
    #[test]
    fn sample_caprice() {
        let Some(out) = std::env::var_os("CAPRICE_SAMPLE_OUT") else { return };
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("A document with a picture");
        h.key(Key::E, Modifiers::COMMAND);
        h.key(Key::Enter, Modifiers::NONE);
        h.key(Key::L, Modifiers::COMMAND);
        h.type_text("Text before the picture, and then the picture itself, centered below:");
        h.key(Key::Enter, Modifiers::NONE);
        let ctx = h.ctx.clone();
        // A gradient so that scaling and orientation are visible.
        let img = image::RgbImage::from_fn(240, 120, |x, y| image::Rgb([(x as f32 / 240.0 * 255.0) as u8, (y as f32 / 120.0 * 255.0) as u8, 150]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        h.app.insert_image_bytes(&ctx, png.into_inner()).unwrap();
        h.key(Key::ArrowUp, Modifiers::NONE);
        h.key(Key::E, Modifiers::COMMAND);
        h.key(Key::ArrowDown, Modifiers::NONE);
        h.type_text("Text after the picture, which continues on the same page.");
        let docx = std::path::PathBuf::from(&out).with_extension("docx");
        std::fs::write(docx, export::to_docx(&h.app.doc).unwrap()).unwrap();
        std::fs::write(out, serde_json::to_string_pretty(&fileio::DocFile::from_doc(&h.app.doc)).unwrap()).unwrap();
    }

    // ------------------------------------------- picture handles, menu, moving

    impl Harness {
        /// Press at one point of the writing area, drag to another, release.
        fn drag_in_page(&mut self, from: egui::Vec2, to: egui::Vec2) {
            let rect = self.app.last_page_rect;
            let sc = self.app.scale_of(rect);
            let abs = |h: &Harness, v: egui::Vec2| rect.min + h.app.doc.setup.margin_origin() * sc + v * sc;
            let (a, b) = (abs(self, from), abs(self, to));
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frames(1, vec![egui::Event::PointerMoved(a)], Modifiers::NONE);
            self.frames(1, vec![button(a, true)], Modifiers::NONE);
            for k in 1..=6 {
                let p = a + (b - a) * (k as f32 / 6.0);
                self.frames(1, vec![egui::Event::PointerMoved(p)], Modifiers::NONE);
            }
            self.frames(1, vec![button(b, false)], Modifiers::NONE);
            self.frames(3, vec![], Modifiers::NONE);
        }

        fn picture_rect(&self) -> egui::Rect {
            let ctx = self.ctx.clone();
            let layout = self.app.page_layout(&ctx, 0, 1.0);
            let p = layout.paras.iter().find(|p| p.image.is_some()).expect("a picture on page 1");
            p.image.unwrap().rect.translate(egui::vec2(0.0, p.y))
        }

        fn with_picture_between_text(&mut self) {
            self.frames(3, vec![], Modifiers::NONE);
            self.type_text("top text");
            self.key(Key::Enter, Modifiers::NONE);
            let ctx = self.ctx.clone();
            self.app.insert_image_bytes(&ctx, images::test_png(200, 100, [9, 99, 199])).unwrap();
            self.type_text("bottom text");
            self.frames(3, vec![], Modifiers::NONE);
        }
    }

    #[test]
    fn rotating_swaps_the_picture_sides_and_exports_turned_pixels() {
        let mut h = Harness::new();
        h.with_picture_between_text();
        let ctx = h.ctx.clone();
        let before = h.picture_rect();
        let (w0, h0) = (before.width(), before.height());
        h.click_in_page(before.center().to_vec2());
        h.app.do_picture_action(&ctx, images::PicAction::RotateRight);
        let after = h.picture_rect();
        assert!((after.width() - w0).abs() < 0.1, "the width setting stays");
        assert!((after.height() - w0 * (w0 / h0)).abs() < 0.5 || after.height() > h0, "taller than wide now: {after:?}");
        assert_eq!(h.app.doc.images[0].rotation, 1);
        // Four right turns come full circle.
        for _ in 0..3 {
            h.app.do_picture_action(&ctx, images::PicAction::RotateRight);
        }
        assert_eq!(h.app.doc.images[0].rotation, 0);
        h.app.do_picture_action(&ctx, images::PicAction::RotateLeft);
        assert_eq!(h.app.doc.images[0].rotation, 3);
        // The file keeps the rotation and the original pixels.
        let json = serde_json::to_string(&fileio::DocFile::from_doc(&h.app.doc)).unwrap();
        let back = serde_json::from_str::<fileio::DocFile>(&json).unwrap().into_doc();
        assert_eq!(back.images[0].rotation, 3);
        assert_eq!(back.images[0].bytes, h.app.doc.images[0].bytes);
        // The Word export turns the pixels: 200x100 becomes 100x200.
        let (bytes, ext) = images::export_media(&h.app.doc.images[0]);
        assert_eq!(ext, "png");
        assert_eq!(images::describe(&bytes).unwrap().1, (100, 200));
    }

    #[test]
    fn rotated_uvs_put_the_texture_corners_where_they_belong() {
        let c = images::rotated_uv;
        assert_eq!((c(0.0, 0.0, 0), c(1.0, 0.0, 0)), (egui::pos2(0.0, 0.0), egui::pos2(1.0, 0.0)));
        // Turned right once, the top-left of the screen shows the texture's bottom-left.
        assert_eq!(c(0.0, 0.0, 1), egui::pos2(0.0, 1.0));
        assert_eq!(c(1.0, 0.0, 1), egui::pos2(0.0, 0.0));
        assert_eq!(c(0.0, 0.0, 2), egui::pos2(1.0, 1.0));
        assert_eq!(c(0.0, 0.0, 3), egui::pos2(1.0, 0.0));
    }

    #[test]
    fn handles_resize_keeping_the_proportions() {
        use images::Handle;
        let se = Handle { kx: 1, ky: 1 };
        assert_eq!(se.new_width(100.0, 0.5, egui::vec2(20.0, 3.0)), 120.0, "dragging right grows it");
        assert_eq!(se.new_width(100.0, 0.5, egui::vec2(1.0, 20.0)), 140.0, "dragging down counts via the aspect ratio");
        let nw = Handle { kx: -1, ky: -1 };
        assert_eq!(nw.new_width(100.0, 0.5, egui::vec2(-20.0, 0.0)), 120.0, "the left handle grows it when dragged left");
        let n = Handle { kx: 0, ky: -1 };
        assert_eq!(n.new_width(100.0, 0.5, egui::vec2(50.0, -10.0)), 120.0, "side handles ignore the other axis");
    }

    #[test]
    fn dragging_a_corner_handle_resizes_the_selected_picture() {
        let mut h = Harness::new();
        h.with_picture_between_text();
        let pic = h.picture_rect();
        h.click_in_page(pic.center().to_vec2()); // select it
        assert!(h.app.picture_paragraph().is_some());
        let width_before = h.app.doc.images[0].width_pt;
        let corner = pic.right_bottom();
        h.drag_in_page(corner.to_vec2(), corner.to_vec2() + egui::vec2(-60.0, -30.0));
        let after = h.app.doc.images[0].width_pt;
        assert!(after < width_before - 40.0, "dragging the bottom-right corner inwards shrinks it: {width_before} -> {after}");
        let rect = h.picture_rect();
        assert!((rect.height() / rect.width() - 0.5).abs() < 0.01, "proportions are kept");
        assert_eq!(h.app.doc.visible_text().matches(model::IMAGE_CHAR).count(), 1, "resizing did not turn into a move or a selection change");
    }

    #[test]
    fn right_click_opens_the_picture_menu_only_on_a_picture() {
        let mut h = Harness::new();
        h.with_picture_between_text();
        let pic = h.picture_rect();
        let rect = h.app.last_page_rect;
        let sc = h.app.scale_of(rect);
        let origin = rect.min + h.app.doc.setup.margin_origin() * sc;
        let abs = |v: egui::Vec2| origin + v * sc;
        let secondary = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        let on_text = abs(egui::vec2(10.0, 5.0));
        h.frames(1, vec![egui::Event::PointerMoved(on_text)], Modifiers::NONE);
        h.frames(1, vec![secondary(on_text)], Modifiers::NONE);
        assert!(h.app.pic_menu.is_none());
        let on_pic = abs(pic.center().to_vec2());
        h.frames(1, vec![egui::Event::PointerMoved(on_pic)], Modifiers::NONE);
        h.frames(1, vec![secondary(on_pic)], Modifiers::NONE);
        assert!(h.app.pic_menu.is_some());
        assert!(h.app.picture_paragraph().is_some(), "right-clicking selects the picture");
    }

    #[test]
    fn dragging_a_picture_moves_it_between_paragraphs_as_one_undo_step() {
        let mut h = Harness::new();
        h.with_picture_between_text();
        assert_eq!(h.text(), format!("top text\n{}\nbottom text", model::IMAGE_CHAR));
        let pic = h.picture_rect();
        // Drag it up above the first line.
        h.drag_in_page(pic.center().to_vec2(), egui::vec2(60.0, 0.5));
        assert_eq!(h.text(), format!("{}\ntop text\nbottom text", model::IMAGE_CHAR), "the picture is now first");
        assert!(h.app.picture_paragraph().is_some(), "and still selected");
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.text(), format!("top text\n{}\nbottom text", model::IMAGE_CHAR), "one undo puts it back");
        h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(h.text().starts_with(model::IMAGE_CHAR), "and redo moves it again");
    }

    #[test]
    fn alt_arrows_nudge_the_selected_picture_by_a_paragraph() {
        let mut h = Harness::new();
        h.with_picture_between_text();
        let pic = h.picture_rect();
        h.click_in_page(pic.center().to_vec2());
        h.key(Key::ArrowUp, Modifiers::ALT);
        assert!(h.text().starts_with(model::IMAGE_CHAR), "moved above 'top text': {:?}", h.text());
        h.key(Key::ArrowDown, Modifiers::ALT);
        assert_eq!(h.text(), format!("top text\n{}\nbottom text", model::IMAGE_CHAR));
    }

    #[test]
    fn deleting_a_selected_picture_removes_its_paragraph_too() {
        let mut h = Harness::new();
        h.with_picture_between_text();
        let pic = h.picture_rect();
        h.click_in_page(pic.center().to_vec2());
        h.key(Key::Delete, Modifiers::NONE);
        assert_eq!(h.text(), "top text\nbottom text");
    }

    /// A printing system that keeps what it is sent.
    struct Spool {
        printers: print::Printers,
        jobs: std::sync::Mutex<Vec<(print::Job, Vec<u8>)>>,
    }

    impl print::Spooler for Spool {
        fn printers(&self) -> Result<print::Printers, String> {
            Ok(self.printers.clone())
        }

        fn print(&self, job: &print::Job, file: &std::path::Path) -> Result<String, String> {
            self.jobs.lock().unwrap().push((job.clone(), std::fs::read(file).map_err(|e| e.to_string())?));
            Ok("request id is Home-1 (1 file(s))".into())
        }
    }

    impl Harness {
        /// Print through a spool with these printers rather than the system's.
        fn spool(&mut self, names: &[&str], default: Option<&str>) -> std::sync::Arc<Spool> {
            let printers = print::Printers { names: names.iter().map(|n| n.to_string()).collect(), default: default.map(Into::into) };
            let spool = std::sync::Arc::new(Spool { printers, jobs: Default::default() });
            self.app.print.spooler = spool.clone();
            spool
        }

        /// Draw frames until `done`, as an answer from another thread comes.
        fn frames_until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
            for _ in 0..400 {
                if done(&self.app) {
                    return;
                }
                self.frames(1, vec![], Modifiers::NONE);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            panic!("no {what} (status {:?}, print window {})", self.app.shown_status, self.app.print.open);
        }
    }

    /// How many pages a PDF has, from its page tree.
    fn pdf_pages(pdf: &[u8]) -> usize {
        let text = String::from_utf8_lossy(pdf);
        let at = text.find("/Count ").expect("a page tree");
        text[at + 7..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap()
    }

    #[test]
    fn ctrl_p_prints_the_page_shown_on_the_default_printer() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        let spool = h.spool(&["Office_Laser", "Home"], Some("Home"));
        let ctx = h.ctx.clone();
        h.app.go_to_page(&ctx, 2);
        h.frames(120, vec![], Modifiers::NONE);
        h.key(Key::P, Modifiers::COMMAND);
        h.frames_until("printers", |app| app.print.to.is_some());
        assert_eq!(h.app.print.to.as_deref(), Some("Home"), "the system's default printer");
        let at = h.widget_rect("Print");
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.widget_rect("Print"), at, "the window keeps its size");
        h.click_widget("This page (3)");
        h.click_widget("Print");
        h.frames_until("answer from the printer", |app| app.shown_status.contains("sent"));
        assert_eq!(h.app.shown_status, "- sent to Home");
        assert!(!h.app.print.open, "the window closes");
        let jobs = spool.jobs.lock().unwrap();
        let (job, pdf) = &jobs[0];
        assert_eq!((job.printer.as_str(), job.copies, job.two_sided, job.media), ("Home", 1, false, Some("A4")));
        assert_eq!(pdf_pages(pdf), 1);
    }

    #[test]
    fn print_sends_copies_of_some_pages_to_the_printer_chosen_from_the_menu() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        let spool = h.spool(&["Office_Laser", "Home"], Some("Home"));
        h.key(Key::P, Modifiers::COMMAND);
        h.frames_until("printers", |app| app.print.to.is_some());
        h.click_widget("Home");
        h.click_widget("Office Laser");
        assert_eq!(h.app.print.to.as_deref(), Some("Office_Laser"));
        (h.app.print.from, h.app.print.upto, h.app.print.copies) = (2, 3, 2);
        h.click_widget("From");
        h.click_widget("Both sides of the paper");
        h.click_widget("Print");
        h.frames_until("answer from the printer", |app| app.shown_status.contains("sent"));
        let jobs = spool.jobs.lock().unwrap();
        let (job, pdf) = &jobs[0];
        assert_eq!((job.printer.as_str(), job.copies, job.two_sided), ("Office_Laser", 2, true));
        assert_eq!(pdf_pages(pdf), 2);
        // Asked again when it opens next, the writer's choice stays.
        drop(jobs);
        h.key(Key::P, Modifiers::COMMAND);
        h.frames_until("printers", |app| app.print.asking_done());
        assert_eq!(h.app.print.to.as_deref(), Some("Office_Laser"));
    }

    #[test]
    fn with_no_printer_set_up_print_says_so_and_saves_every_page_as_a_pdf() {
        let mut h = Harness::new();
        pages_of_text(&mut h);
        h.spool(&[], None);
        h.click_widget("File");
        h.click_widget("Print… Ctrl+P");
        h.frames_until("printers", |app| app.print.asking_done());
        assert_eq!(h.app.print.to, None, "a PDF file");
        assert!(h.widget_rect("Printer settings…").is_some(), "the way to add one");
        assert!(h.widget_rect("Save PDF…").is_some());
        let path = std::env::temp_dir().join(format!("caprice-print-test-{}.pdf", std::process::id()));
        let ctx = h.ctx.clone();
        h.app.print_pdf_to(&ctx, path.clone());
        let pdf = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        assert_eq!(pdf_pages(&pdf), h.app.doc.pages());
        assert_eq!(h.app.status, format!("- saved {}", path.file_name().unwrap().to_string_lossy()));
    }

    #[test]
    fn each_printed_page_holds_the_text_of_that_page_and_its_number() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Plain words, ");
        h.key(Key::B, Modifiers::COMMAND);
        h.type_text("bold words");
        h.key(Key::B, Modifiers::COMMAND);
        h.type_text(&format!(" and more. {}", "It was nearly midnight and the Prime Minister sat alone. ".repeat(160)));
        let ctx = h.ctx.clone();
        let mut setup = h.app.doc.setup.clone();
        setup.footer = model::Band::page_numbers();
        h.app.set_setup(&ctx, setup);
        assert!(h.app.doc.pages() >= 3);
        let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        for i in 0..h.app.doc.pages() {
            let span = h.app.doc.spans[i];
            let page: String = h.app.doc.flow.text[span.bstart..span.bend].chars().filter(|c| !model::is_terminator(*c)).collect();
            assert_eq!(squeeze(&h.app.printed_text(&ctx, i)), squeeze(&format!("{page}{}", i + 1)), "page {}", i + 1);
        }
    }

    #[test]
    fn a_picture_is_printed_with_its_page() {
        let mut h = Harness::new();
        h.with_picture_between_text();
        let ctx = h.ctx.clone();
        let pdf = h.app.pdf(&ctx, 0..=0).unwrap();
        assert!(String::from_utf8_lossy(&pdf).contains("/Subtype/Image"));
        assert_eq!(squeeze_ws(&h.app.printed_text(&ctx, 0)), "toptextbottomtext");
    }

    fn squeeze_ws(s: &str) -> String {
        s.chars().filter(|c| !c.is_whitespace()).collect()
    }

    #[test]
    fn a_story_in_a_font_not_installed_takes_the_pages_it_takes_in_its_twin_and_keeps_its_name() {
        let pairs = [("Times New Roman", "Liberation Serif"), ("Arial", "Liberation Sans"), ("Courier New", "Liberation Mono")];
        let probe = Harness::new();
        let Some((missing, twin)) = pairs.into_iter().find(|(m, t)| !probe.app.fonts.is_installed(m) && probe.app.fonts.is_installed(t))
        else {
            eprintln!("no pair here with only the twin installed");
            return;
        };
        let pages_in = |font: &str| {
            let mut h = Harness::new();
            h.frames(3, vec![], Modifiers::NONE);
            h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(120));
            for st in &mut h.app.doc.flow.styles {
                st.font = font.into();
            }
            let mut h = h.reopened(&format!("twin-{}", font.replace(' ', "-")));
            h.frames(3, vec![], Modifiers::NONE);
            let (ctx, typing) = (h.ctx.clone(), h.app.typing.clone());
            h.app.doc.full_paginate(&ctx, &typing);
            assert!(h.app.fonts.families.iter().any(|(f, _)| f == font), "{font} is offered");
            assert!(serde_json::to_string(&h.app.doc_file()).unwrap().contains(&format!("\"{font}\"")), "the file keeps the name");
            h.app.doc.spans.iter().map(|s| s.start).collect::<Vec<_>>()
        };
        let twin_pages = pages_in(twin);
        assert!(twin_pages.len() > 1);
        assert_eq!(pages_in(missing), twin_pages, "{missing} drawn with {twin}");
    }

    #[test]
    fn a_story_opened_in_a_font_not_yet_loaded_has_the_pages_that_font_gives() {
        let font = "Liberation Mono";
        if !Harness::new().app.fonts.is_installed(font) {
            eprintln!("{font} is not installed here");
            return;
        }
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(120));
        for st in &mut h.app.doc.flow.styles {
            st.font = font.into();
        }
        // Opened, the font is loaded then, and drawn from the next frame (in the browser, once its
        // files have come): the pages measured before it are measured again.
        let mut h = h.reopened("font-later");
        h.frames(3, vec![], Modifiers::NONE);
        let shown: Vec<usize> = h.app.doc.spans.iter().map(|s| s.start).collect();
        let (ctx, typing) = (h.ctx.clone(), h.app.typing.clone());
        h.app.doc.full_paginate(&ctx, &typing);
        assert_eq!(shown, h.app.doc.spans.iter().map(|s| s.start).collect::<Vec<_>>());
    }

    impl Harness {
        /// Let `secs` go by with nothing done, as the clock the app reads sees it.
        fn wait(&mut self, secs: f64) {
            self.time += secs;
            self.frames(2, vec![], Modifiers::NONE);
        }

        /// Ask for the window to close, as its close button does.
        fn close_window(&mut self) {
            self.time += 1.0 / 60.0;
            let mut input = egui::RawInput {
                time: Some(self.time),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(self.width, self.height))),
                ..Default::default()
            };
            let closing = egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() };
            input.viewports.insert(egui::ViewportId::ROOT, closing);
            let app = &mut self.app;
            self.ctx.run_ui(input, |ui| app.frame(ui)).textures_delta.clear();
            self.frames(2, vec![], Modifiers::NONE);
        }
    }

    /// A folder of its own for a test's files, empty.
    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("caprice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A harness as Caprice is opened without a file: the welcome page up, the stories opened
    /// lately kept in `dir`.
    fn started_without_a_file(dir: &std::path::Path) -> Harness {
        let mut h = Harness::new();
        h.app.start = start::Start::kept_in(Some(dir.join("recent.json")));
        h.app.start.open = true;
        h.frames(3, vec![], Modifiers::NONE);
        h
    }

    impl Harness {
        /// Every text painted in the last frame, top to bottom as painted, one a line.
        fn painted_texts(&self) -> String {
            let texts = self.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.as_str()),
                _ => None,
            });
            texts.collect::<Vec<_>>().join("\n")
        }

        /// Where `text` was painted last frame.
        fn painted_at(&self, text: &str) -> Option<egui::Pos2> {
            self.painted.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == text => Some(t.pos),
                _ => None,
            })
        }

        /// The texts painted last frame with a letter their font does not have (an empty box on screen).
        fn missing_glyphs(&self) -> Vec<String> {
            let jobs = self.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) => Some(&t.galley.job),
                _ => None,
            });
            let sections = jobs.flat_map(|job| job.sections.iter().map(|s| (&s.format.font_id, &job.text[s.byte_range.start.0..s.byte_range.end.0])));
            sections.filter(|(font, text)| text.chars().any(|c| self.missing_glyph(font, c))).map(|(_, text)| text.to_owned()).collect()
        }

        /// Whether `c` is drawn as egui's empty box in `font`. egui's `has_glyph` says no as well
        /// for every letter of the face that has the box, which in the monospace family is the
        /// whole face: those are told by their drawing.
        fn missing_glyph(&self, font: &egui::FontId, c: char) -> bool {
            self.ctx.fonts_mut(|f| {
                if f.has_glyph(font, c) {
                    return false;
                }
                let mut drawn = |c: char| f.layout_no_wrap(c.to_string(), font.clone(), egui::Color32::WHITE).rows.first()
                    .and_then(|r| r.row.glyphs.first().map(|g| g.uv_rect));
                drawn(c).is_some_and(|uv| Some(uv) == drawn('\u{25fb}'))
            })
        }
    }

    #[test]
    fn opened_without_a_file_caprice_welcomes_with_new_stories_and_the_ones_last_opened() {
        let dir = test_dir("start");
        let mut h = started_without_a_file(&dir);
        let labels = h.labels();
        for kind in start::Kind::ALL {
            assert!(labels.contains(kind.name()), "{} is offered:\n{labels}", kind.name());
        }
        assert!(labels.contains("Open another\u{2026}"));
        assert!(h.painted_texts().contains("Stories you open or save will be here"), "nothing opened yet");
        assert!(h.painted_at("Untitled").is_none(), "no desk and toolbar behind it");
        h.type_text("x");
        assert_eq!(h.text(), "", "the story takes no typing behind it");

        h.click_widget("Blank page");
        assert!(!h.app.start.open);
        h.type_text("The mill stood by the river");
        h.app.save_to(dir.join("first.caprice"));
        h.app.keep.clock = Some(10_000);
        h.app.save_to(dir.join("second.caprice"));
        let mut gone = Harness::new();
        gone.frames(3, vec![], Modifiers::NONE);
        gone.app.start = start::Start::kept_in(Some(dir.join("recent.json")));
        gone.app.save_to(dir.join("gone.caprice"));
        std::fs::remove_file(dir.join("gone.caprice")).unwrap();

        // Opened again, it tells about them newest first: what they hold, and when last opened.
        let mut again = started_without_a_file(&dir);
        again.app.keep.clock = Some(10_000 + 3 * 3600);
        again.frames(2, vec![], Modifiers::NONE);
        let painted = again.painted_texts();
        assert!(!painted.contains("gone"), "a file deleted since is left out");
        let (first, second) = (again.painted_at("first").unwrap(), again.painted_at("second").unwrap());
        assert!(second.y < first.y, "newest first:\n{painted}");
        assert!(painted.contains("Opened 3 hours ago"), "{painted}");
        assert!(painted.contains("\u{201c}The mill stood by the river\u{201d}"), "its first words:\n{painted}");
        assert!(painted.contains("6 words  \u{b7}  A4"), "{painted}");

        again.click_widget("first");
        assert!(!again.app.start.open);
        assert_eq!(again.text(), "The mill stood by the river");
        assert_eq!(again.app.path.as_deref().and_then(|p| p.file_name()), Some(std::ffi::OsStr::new("first.caprice")));
        assert_eq!(again.app.start.recent[0].path.file_name(), Some(std::ffi::OsStr::new("first.caprice")), "now on top");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_welcome_shows_the_emblem_beside_the_name_its_pencil_drawing() {
        let dir = test_dir("start-emblem");
        let mut h = started_without_a_file(&dir);
        // Where the round ends of the loop and its dot are: they move as the pencil draws.
        let dots = |h: &Harness| -> Vec<(i32, i32)> {
            h.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::Circle(c) if c.radius < 10.0 => Some((c.center.x as i32, c.center.y as i32)),
                _ => None,
            }).collect()
        };
        let name = h.painted_at("Caprice").expect("the name");
        let header = |d: Vec<(i32, i32)>| d.into_iter().filter(|&(_, y)| (y as f32) < name.y + 100.0).collect::<Vec<_>>();
        let before = header(dots(&h));
        h.wait(1.0);
        let after = header(dots(&h));
        assert!(!after.is_empty(), "the loop is drawn in the header");
        assert_ne!(before, after, "the pencil has drawn on");
        assert!(after.iter().all(|&(x, _)| (x as f32) < name.x), "the emblem is left of the name: {after:?} {name:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn on_a_phone_the_greeting_and_the_words_written_today_fit_on_the_screen() {
        let dir = test_dir("start-phone");
        let mut h = started_without_a_file(&dir);
        h.width = 390.0;
        let day = h.app.words.day();
        h.app.words.progress.track("other", day, 1000);
        h.app.words.progress.track("other", day, 2345);
        h.frames(2, vec![], Modifiers::NONE);
        let hello = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text.contains("words written today") => Some(t.clone()),
            _ => None,
        });
        let hello = hello.expect("the greeting tells the words written today");
        let shown: String = hello.galley.rows.iter().map(|r| r.text()).collect();
        assert!(shown.contains("1,345 words written today."), "all of it is shown: {shown:?}");
        assert!(hello.pos.x + hello.galley.rect.right() <= 390.0, "inside the screen: {:?}", hello.visual_bounding_rect());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_sheet_chosen_flies_to_the_desk_while_the_welcome_fades() {
        let dir = test_dir("start-flight");
        let mut h = started_without_a_file(&dir);
        // A blank page: the other kinds load fonts, which tests running alongside share (`fonts::LOADED`).
        h.click_widget("Blank page");
        assert!(h.app.start.flight.is_some(), "on its way");
        assert!(h.painted_texts().contains("BEGIN SOMETHING NEW"), "the welcome is still fading");
        h.type_text("Rain");
        assert_eq!(h.text(), "Rain", "written in at once");
        h.frames((start::FLIGHT * 60.0) as usize + 2, vec![], Modifiers::NONE);
        assert!(h.app.start.flight.is_none(), "landed");
        assert!(!h.painted_texts().contains("BEGIN SOMETHING NEW"), "the welcome is gone");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_lies_on_the_desk_where_the_sheet_chosen_lands_until_it_lands() {
        let dir = test_dir("start-landing");
        let mut h = started_without_a_file(&dir);
        h.click_widget("Blank page");
        h.frames(20, vec![], Modifiers::NONE);
        assert!(h.app.start.flight.is_some(), "still on its way");
        // The desk shows through: no page, and no patch of one colour hiding it (on a desk that
        // shades from top to bottom, or has a garden, that was a block of its own).
        let page = h.app.last_page_rect;
        let over_page = |h: &Harness| {
            h.painted.iter().any(|cs| matches!(&cs.shape, egui::Shape::Rect(r) if r.rect.contains_rect(page.shrink(1.0))))
        };
        assert!(!over_page(&h), "nothing over where the page will lie");
        h.frames((start::FLIGHT * 60.0) as usize + 2, vec![], Modifiers::NONE);
        assert!(over_page(&h), "the page itself, once landed");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_novel_begins_on_book_pages_at_chapter_one_and_a_journal_at_today() {
        let dir = test_dir("start-kinds");
        let mut h = started_without_a_file(&dir);
        h.click_widget("Novel");
        let setup = &h.app.doc.setup;
        assert_eq!((setup.paper_w, setup.paper_h, setup.drop_cap_lines), (432.0, 648.0, 3));
        assert_eq!(setup.footer.text, model::PAGE_FIELD, "numbered");
        assert!(!h.app.unsaved(), "nothing to save until something is written");
        h.type_text("It was late.");
        assert_eq!(h.text(), "Chapter One\nIt was late.");
        assert_eq!(h.app.doc.chapters(false).len(), 1, "a chapter title, then the story");
        let body = h.app.doc.flow.styles.last().unwrap();
        assert_eq!((body.para.align, body.para.kind, body.size), (model::Align::Justify, model::ParaKind::Body, 11.0));
        let font = start::Kind::Novel.font(&h.app.fonts);
        assert_eq!(&*body.font, font, "written in the novel's type");
        std::fs::remove_dir_all(&dir).unwrap();

        let dir = test_dir("start-journal");
        let mut h = started_without_a_file(&dir);
        h.app.keep.clock = Some(1_792_000_000);
        h.click_widget("Journal");
        let setup = &h.app.doc.setup;
        assert_eq!((setup.paper_w, setup.paper_h, setup.footer.look), (420.0, 595.0, model::BandLook::Circle));
        h.type_text("Rain.");
        let today = words::date(1_792_000_000);
        assert_eq!(h.text(), format!("{}\nRain.", today.split(',').next().unwrap()), "today\u{2019}s date as its title");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn with_airy_lines_the_caret_is_as_tall_as_the_letters_beside_it() {
        // Like a journal's lines, in the usual font: the kinds' fonts are shared by tests running alongside (`fonts::LOADED`).
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.set_para(&ctx, |p| p.spacing = 1.35);
        h.type_text("What os.");
        let layout = h.app.doc.layout_page(&ctx, 0, 1.0, &[]);
        let caret = layout.caret_rect(h.app.caret, h.app.prefer_next);
        // The airy lines leave room below the letters; the caret stays beside them.
        let p = layout.paras.last().unwrap();
        let (row, dot) = (&p.galley.rows[0], p.galley.rows[0].glyphs.last().unwrap());
        let top = p.y + row.pos.y + dot.pos.y - dot.font_ascent;
        let letters = top..=top + dot.font_height;
        assert!(dot.line_height > dot.font_height + 3.0, "the line is airy");
        assert!((caret.top() - letters.start()).abs() < 1.0, "the caret begins at the letters' top: {caret:?} {letters:?}");
        assert!((caret.bottom() - letters.end()).abs() < 1.0, "and ends at their foot: {caret:?} {letters:?}");
    }

    #[test]
    fn escape_on_the_welcome_page_begins_a_blank_story() {
        let dir = test_dir("start-escape");
        let mut h = started_without_a_file(&dir);
        h.key(Key::Escape, Modifiers::NONE);
        assert!(!h.app.start.open);
        assert_eq!(h.app.doc.setup, model::PageSetup::default());
        h.type_text("Once");
        assert_eq!(h.text(), "Once");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_with_a_file_saves_itself_half_a_minute_after_a_change() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.keep.autosave = true;
        let dir = test_dir("autosave");
        let path = dir.join("story.caprice");
        h.type_text("Once");
        h.app.save_to(path.clone());
        h.type_text(" upon a time");
        h.wait(6.0);
        h.wait(10.0);
        assert!(h.app.unsaved(), "not straight away");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("upon"));
        h.wait(25.0);
        assert!(!h.app.unsaved(), "saved by itself");
        assert!(std::fs::read_to_string(&path).unwrap().contains("Once upon a time"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn closing_a_story_with_a_file_asks_whether_to_keep_the_changes_already_saved() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.keep.autosave = true;
        let dir = test_dir("close-keeps");
        let path = dir.join("story.caprice");
        h.type_text("Draft");
        h.app.save_to(path.clone());
        h.close_window();
        assert!(h.app.leaving.is_none(), "nothing changed since saving: it just closes");

        h.type_text(", the end");
        h.close_window();
        assert_eq!(h.app.leaving, Some(fileio::Leaving::Close), "it asks");
        assert!(std::fs::read_to_string(&path).unwrap().contains("Draft, the end"), "saved before asking, in case");
        h.click_widget("Keep changes");
        assert!(h.app.may_close);
        assert!(std::fs::read_to_string(&path).unwrap().contains("Draft, the end"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn leaving_a_story_never_saved_tells_what_is_at_stake_and_keeps_a_version() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("leave-never-saved");
        (h.app.keep.dir, h.app.keep.clock) = (Some(dir.join("versions")), Some(5_000_000));
        h.type_text("The Mill");
        let ctx = h.ctx.clone();
        h.app.set_para(&ctx, |p| p.set_chapter_title(true));
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("It was a dark night.");
        assert_eq!(h.app.suggested_name(), "The Mill", "named after its first chapter");

        h.close_window();
        h.frames(2, vec![], Modifiers::NONE);
        let painted = h.painted_texts();
        for said in ["Save \u{201c}The Mill\u{201d}?", "7 words  \u{b7}  1 chapter", "Begun just now", "Not saving still keeps this version under File \u{203a} Versions."] {
            assert!(painted.contains(said), "{said:?} in:\n{painted}");
        }
        assert_eq!(h.missing_glyphs(), Vec::<String>::new(), "every letter is in the font");
        assert!(h.widget_rect("Save\u{2026}").is_some(), "saving asks where");
        h.click_widget("Don\u{2019}t save");
        assert!(h.app.may_close, "it closes");
        let kept = std::fs::read_dir(dir.join("versions").join(&h.app.story_id)).unwrap().count();
        assert!(kept >= 2, "a version of it, and what the story is: {kept}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn leaving_after_saving_tells_how_much_changed_since() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("leave-changed");
        h.app.keep.clock = Some(5_000_000);
        h.type_text("Draft");
        h.app.save_to(dir.join("draft.caprice"));
        h.type_text(" with three more");
        h.app.keep.clock = Some(5_000_000 + 12 * 60);
        h.close_window();
        h.frames(2, vec![], Modifiers::NONE);
        let painted = h.painted_texts();
        assert!(painted.contains("Save changes to \u{201c}draft\u{201d}?"), "{painted}");
        assert!(painted.contains("+3 words since you saved it 12 minutes ago"), "{painted}");
        h.key(Key::Escape, Modifiers::NONE);
        assert!(h.app.leaving.is_none() && !h.app.may_close, "Escape goes back to writing");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keep_or_drop_keeps_its_size_with_the_hint_under_its_buttons() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("keep-or-drop-hint");
        (h.app.keep.autosave, h.app.keep.clock) = (true, Some(3_000_000));
        h.type_text("Draft");
        h.app.save_to(dir.join("story.caprice"));
        h.type_text(", a bad idea");
        h.wait(6.0);
        h.wait(40.0);
        h.close_window();
        h.frames(2, vec![], Modifiers::NONE);
        let hint = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text.starts_with("Enter: ") => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        });
        let hint = hint.expect("the hint is shown");
        for button in ["Cancel", "Drop changes", "Keep changes"] {
            let r = h.widget_rect(button).expect(button);
            assert!(!hint.intersects(r), "{button} at {r:?}, the hint at {hint:?}");
        }
        // It keeps its size, and stays on the screen, the hint just under the buttons.
        let title = "Keep the changes to \u{201c}story\u{201d}?";
        let at = h.painted_at(title).expect("the title shows");
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.painted_at(title), Some(at), "the dialog does not grow");
        let keep = h.widget_rect("Keep changes").unwrap();
        assert!(at.y > 0.0 && keep.bottom() < 900.0, "the title at {at:?}, the buttons at {keep:?}");
        assert!(hint.top() >= keep.bottom() && hint.top() < keep.bottom() + 24.0, "{hint:?} under {keep:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn closing_can_drop_the_changes_since_saving_and_they_stay_in_the_versions() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("close-drops");
        (h.app.keep.autosave, h.app.keep.dir, h.app.keep.clock) = (true, Some(dir.join("versions")), Some(3_000_000));
        let path = dir.join("story.caprice");
        h.type_text("Draft");
        h.app.save_to(path.clone());
        h.type_text(", a bad idea");
        h.wait(6.0);
        h.wait(40.0);
        assert!(std::fs::read_to_string(&path).unwrap().contains("a bad idea"), "saved by itself");
        h.close_window();
        h.click_widget("Drop changes");
        assert!(h.app.may_close);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("Draft") && !saved.contains("a bad idea"), "the file is as saved by hand");
        h.app.open_versions();
        assert!(h.app.keep.mine.iter().any(|k| std::fs::read_to_string(&k.file).unwrap().contains("a bad idea")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changes_since_saving_can_be_dropped_from_the_file_menu_and_a_story_never_saved_still_asks() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.keep.autosave = true;
        h.type_text("Draft");
        h.close_window();
        assert_eq!(h.app.leaving, Some(fileio::Leaving::Close), "never saved: save or not");
        assert!(h.widget_rect("Don\u{2019}t save").is_some());
        h.key(Key::Escape, Modifiers::NONE);

        let dir = test_dir("revert");
        h.app.save_to(dir.join("story.caprice"));
        h.type_text(" and more");
        h.click_widget("File");
        h.click_widget("Drop changes since saving ");
        assert_eq!(h.text(), "Draft");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn versions_are_kept_while_writing_and_going_back_keeps_the_story_as_it_was() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("versions");
        (h.app.keep.dir, h.app.keep.clock) = (Some(dir.clone()), Some(1_000_000));
        h.type_text("First draft");
        h.wait(6.0);
        h.app.keep.clock = Some(1_000_600);
        h.type_text(", then more");
        h.wait(150.0);
        h.app.keep.clock = Some(1_000_700);
        h.type_text(" and more");
        h.wait(160.0);
        assert_eq!(std::fs::read_dir(dir.join(&h.app.story_id)).unwrap().count(), 3, "two versions, five minutes apart, and what the story is");

        h.app.keep.clock = Some(1_000_900);
        h.click_widget("File");
        h.click_widget("Versions… "); // with room for a shortcut
        h.click_widget("15 minutes ago");
        assert_eq!(h.text(), "First draft");
        assert!(h.app.unsaved());
        // Changed and gone back again, what it held is kept first, to come back to in turn.
        h.key(Key::End, Modifiers::COMMAND);
        h.type_text(" revised");
        h.click_widget("3 minutes ago");
        assert_eq!(h.text(), "First draft, then more and more");
        assert_eq!(h.app.keep.mine.len(), 3);
        h.click_widget("just now");
        assert_eq!(h.text(), "First draft revised");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_never_saved_is_kept_when_caprice_closes_and_opens_again_from_versions() {
        let dir = test_dir("never-saved");
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        (h.app.keep.dir, h.app.keep.clock) = (Some(dir.clone()), Some(2_000_000));
        h.type_text("A story never saved");
        eframe::App::on_exit(&mut h.app);

        let mut later = Harness::new();
        later.frames(3, vec![], Modifiers::NONE);
        (later.app.keep.dir, later.app.keep.clock) = (Some(dir.clone()), Some(2_000_120));
        later.click_widget("File");
        later.click_widget("Versions… "); // with room for a shortcut
        later.click_widget("Stories never saved");
        later.click_widget("Untitled, 2 minutes ago");
        assert_eq!(later.text(), "A story never saved");
        assert_eq!(later.app.path, None);
        assert_eq!(later.app.story_id, h.app.story_id, "it goes on keeping versions with the others");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ctrl_h_renames_someone_once_and_everywhere_in_one_undo_step_keeping_the_bold() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Ann met Anne. Ann laughed. ann sang.");
        h.key(Key::Home, Modifiers::COMMAND);
        for _ in 0..3 {
            h.shift(Key::ArrowRight);
        }
        h.key(Key::B, Modifiers::COMMAND);
        h.key(Key::Home, Modifiers::COMMAND); // finding starts from the caret
        h.key(Key::H, Modifiers::CTRL);
        h.type_text("Ann");
        assert_eq!(h.app.search.matches.len(), 4, "Anne too, and ann");
        h.click_widget("Whole words");
        assert_eq!(h.app.search.matches.len(), 3);
        h.click_widget(search::REPLACE_FIELD);
        h.type_text("Mara");
        h.click_widget("Replace");
        assert_eq!(h.text(), "Mara met Anne. Ann laughed. ann sang.");
        assert!(h.app.doc.flow.styles[..4].iter().all(|s| s.bold) && !h.app.doc.flow.styles[4].bold, "bold as the name was");
        assert_eq!(h.app.search.current, 0, "on to the next");
        h.click_widget("Match case");
        assert_eq!(h.app.search.matches.len(), 1);
        h.click_widget("Match case");
        h.click_widget("All");
        assert_eq!(h.text(), "Mara met Anne. Mara laughed. Mara sang.");
        assert_eq!(h.app.shown_status, "- replaced 2 times");
        h.key(Key::Escape, Modifiers::NONE);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.text(), "Mara met Anne. Ann laughed. ann sang.", "all at once is one step back");
    }

    impl Harness {
        /// The text of every label in the last frame, as a screen reader reads it.
        fn labels(&mut self) -> String {
            self.ctx.enable_accesskit();
            self.frames(2, vec![], Modifiers::NONE);
            let nodes = self.access.as_ref().map_or(&[][..], |t| &t.nodes[..]);
            nodes.iter().filter_map(|(_, n)| n.value().or(n.label())).collect::<Vec<_>>().join("\n")
        }
    }

    #[test]
    fn document_info_tells_the_words_of_the_story_and_selection_and_todays_towards_the_goal() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.wait(6.0);
        h.type_text("It was nearly midnight \u{2014} and dark.");
        assert!(!h.labels().contains("6 words"), "no count in sight while writing");
        h.shift(Key::ArrowLeft);
        h.key(Key::ArrowLeft, Modifiers::SHIFT | Modifiers::COMMAND);
        h.key(Key::ArrowLeft, Modifiers::SHIFT | Modifiers::COMMAND);
        h.wait(6.0);
        h.app.words.progress.goal = 500;
        h.click_widget("File");
        h.click_widget("Document info… ");
        let shown: Vec<String> = h.labels().lines().map(str::to_owned).collect();
        let created = words::date(h.app.created);
        for line in ["Untitled", "Not saved yet", "Words", "6", "Selection", "2 words", "Today", "6 of 500 words", &created] {
            assert!(shown.iter().any(|l| l == line), "{line:?} in {shown:?}");
        }
    }

    #[test]
    fn a_story_keeps_when_it_was_begun_and_an_older_file_takes_its_own_date() {
        let dir = test_dir("created");
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.created = 1_700_000_000;
        h.type_text("Begun long ago");
        h.app.save_to(dir.join("story.caprice"));
        let other = h.reopened("created");
        assert_eq!(other.app.created, 1_700_000_000);

        let old = dir.join("old.caprice");
        let json = serde_json::to_string(&h.app.doc_file()).unwrap().replace(r#","created":1700000000"#, "");
        assert!(!json.contains("created"));
        std::fs::write(&old, json).unwrap();
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.open_path(&ctx, old.clone());
        let file_time = std::fs::metadata(&old).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert!(h.app.created.abs_diff(file_time) < 5, "the file's date");
        assert!(!h.app.unsaved(), "opening it is no change");
        std::fs::remove_dir_all(dir).unwrap();
    }

    // ------------------------------------------- the Insert menu: headers, footers, text boxes

    /// The text of everything the last frame painted, galley by galley.
    fn painted_texts(h: &Harness) -> Vec<String> {
        h.painted.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { Some(t.galley.job.text.clone()) } else { None }).collect()
    }

    /// Two chapters, each on a page of its own.
    fn two_chapters(h: &mut Harness) {
        h.frames(3, vec![], Modifiers::NONE);
        let st = h.app.typing.clone();
        let mut title = model::ParaAttrs::default();
        title.set_chapter_title(true);
        let text = "The Mill\nWords about the mill.\u{c}The River\nWords about the river.\n";
        let mut styles: Vec<model::Style> = text.chars().map(|c| if model::is_terminator(c) { st.with_para(Default::default()) } else { st.clone() }).collect();
        styles[8] = st.with_para(title);
        styles[40] = st.with_para(title);
        h.app.doc.flow = model::Flow { text: text.into(), styles };
        let ctx = h.ctx.clone();
        h.app.doc.full_paginate(&ctx, &st);
        h.app.set_caret(&ctx, 0, false);
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 2);
    }

    #[test]
    fn a_header_and_footer_from_the_insert_menu_show_each_pages_chapter_and_number_and_print() {
        let mut h = Harness::new();
        two_chapters(&mut h);
        let pages = h.app.doc.spans.clone();
        h.click_widget("Insert");
        h.click_widget("Header ⏵");
        h.click_widget("Filigree");
        assert_eq!(h.app.doc.setup.header.look, model::BandLook::Filigree);
        assert!(painted_texts(&h).iter().filter(|t| *t == "The Mill").count() >= 2, "the chapter shows over the page: {:?}", painted_texts(&h));
        // One thing at a time: the page number, the chapter or words of one's own.
        h.click_widget("Page number");
        assert_eq!(h.app.doc.setup.header.text, "{page}");
        assert!(h.widget_rect("Header text").is_none(), "no field for the page number");
        h.click_widget("Own text");
        h.click_widget("Header text");
        h.type_text("The Mill Press");
        assert_eq!(h.app.doc.setup.header.text, "The Mill Press");
        h.click_widget("Chapter title");
        assert_eq!(h.app.doc.setup.header.text, "{chapter}");
        assert!(h.widget_rect("Header text").is_none());
        h.click_widget("Footer ⏵");
        h.click_widget("Circle");
        assert_eq!(h.app.doc.setup.footer.look, model::BandLook::Circle);
        h.click_widget("Plum");
        assert_eq!(h.app.doc.setup.footer.color, bands::ACCENTS[7].1);
        assert_eq!(h.app.doc.spans, pages, "they take no room from the text");
        assert!(h.app.unsaved(), "a change to save");

        // Each page its own, on paper too, then in the file and in Word.
        let ctx = h.ctx.clone();
        let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(squeeze(&h.app.printed_text(&ctx, 0)), "TheMillWordsaboutthemill.TheMill1");
        assert_eq!(squeeze(&h.app.printed_text(&ctx, 1)), "TheRiverWordsabouttheriver.TheRiver2");
        let other = h.reopened("header-footer");
        assert_eq!((&other.app.doc.setup.header, &other.app.doc.setup.footer), (&h.app.doc.setup.header, &h.app.doc.setup.footer));
        let docx = export::to_docx(&h.app.doc).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
        let mut header = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/header1.xml").unwrap(), &mut header).unwrap();
        assert!(header.contains("STYLEREF"), "{header}");
        assert!(zip.by_name("word/footer1.xml").is_ok());

        // Taken off again.
        let mills = |h: &Harness| painted_texts(h).iter().filter(|t| *t == "The Mill").count();
        assert_eq!(mills(&h), 2, "the title, and the header over it");
        h.click_widget("Header ⏵");
        h.click_widget("Remove header");
        assert!(!h.app.doc.setup.header.is_on());
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(mills(&h), 1, "only the title");
    }

    /// On the page shown, through Page > Page numbers: hide the numbers (`None`), or give the page
    /// a number of its own, typed as the writer would.
    fn number_from_page_shown(h: &mut Harness, page: usize, number: Option<&str>) {
        let ctx = h.ctx.clone();
        h.app.turn_to(&ctx, page, false);
        h.frames(60, vec![], Modifiers::NONE);
        h.click_widget("Page");
        h.click_widget("Page numbers ⏵");
        match number {
            None => h.click_widget("Show page numbers"),
            Some(k) => {
                h.click_widget("Page number");
                h.key(Key::A, Modifiers::COMMAND);
                h.type_text(k);
                h.key(Key::Enter, Modifiers::NONE);
            }
        }
        h.key(Key::Escape, Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
    }

    #[test]
    fn page_numbers_are_added_at_the_bottom_from_their_menu_and_written_in_roman_as_typed() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Front matter.");
        h.key(Key::Enter, Modifiers::COMMAND);
        h.type_text("The story.");
        h.frames(60, vec![], Modifiers::NONE);
        assert!(!h.app.doc.setup.footer.text.contains(model::PAGE_FIELD), "no numbers to begin with");
        h.click_widget("Page");
        h.click_widget("Page numbers ⏵");
        h.click_widget("Add page numbers at the bottom");
        h.key(Key::Escape, Modifiers::NONE);
        let ctx = h.ctx.clone();
        let squeeze = |s: String| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(squeeze(h.app.printed_text(&ctx, 1)), "Thestory.2");

        // The second page as roman "v", typed so.
        h.click_widget("Page");
        h.click_widget("Page numbers ⏵");
        h.click_widget("i, ii, iii");
        h.key(Key::Escape, Modifiers::NONE);
        number_from_page_shown(&mut h, 1, Some("v"));
        assert_eq!(squeeze(h.app.printed_text(&ctx, 1)), "Thestory.v");
        assert_eq!(squeeze(h.app.printed_text(&ctx, 0)), "Frontmatter.1", "the page before as it was");

        // The menu lists the change, in letters the font has (no empty squares).
        h.click_widget("Page");
        h.click_widget("Page numbers ⏵");
        assert!(h.widget_rect("Undo Page 2").is_some(), "the change can be undone");
        let missing = h.missing_glyphs();
        assert!(missing.is_empty(), "drawn without a glyph: {missing:?}");
    }

    #[test]
    fn page_numbers_start_again_after_the_contents_and_leave_out_the_appendix_wherever_its_text_goes() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let st = h.app.typing.clone();
        let mut title = model::ParaAttrs::default();
        title.set_chapter_title(true);
        let text = "The Mill\nWords about the mill.\u{c}The River\nWords about the river.\u{c}Maps\nThe maps.\n";
        let mut styles: Vec<model::Style> = text.chars().map(|c| if model::is_terminator(c) { st.with_para(Default::default()) } else { st.clone() }).collect();
        for (c, ch) in text.chars().enumerate() {
            if ch == '\n' && (c == 8 || c == 40 || c == 68) {
                styles[c] = st.with_para(title);
            }
        }
        h.app.doc.flow = model::Flow { text: text.into(), styles };
        let ctx = h.ctx.clone();
        h.app.doc.full_paginate(&ctx, &st);
        h.click_widget("Insert");
        h.click_widget("Footer ⏵");
        h.click_widget("Plain");
        h.key(Key::Escape, Modifiers::NONE);
        h.click_widget("Page");
        h.click_widget("Contents pages");
        h.key(Key::Escape, Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.pages(), 4, "the contents, two chapters and the maps");
        let shown = |h: &Harness| h.app.doc.page_numbers().iter().map(|n| n.label()).collect::<Vec<_>>();
        let s = |t: &str| Some(t.to_owned());
        assert_eq!(shown(&h), [s("1"), s("2"), s("3"), s("4")], "every page counts, as before");

        // No number on the contents, the story from 1, none on the maps.
        number_from_page_shown(&mut h, 0, None);
        number_from_page_shown(&mut h, 1, Some("1"));
        number_from_page_shown(&mut h, 3, None);
        assert_eq!(shown(&h), [None, s("1"), s("2"), None]);
        let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(squeeze(&h.app.printed_text(&ctx, 1)), "TheMillWordsaboutthemill.1");
        assert_eq!(squeeze(&h.app.printed_text(&ctx, 3)), "MapsThemaps.", "no footer at all");
        let contents = squeeze(&h.app.printed_text(&ctx, 0));
        let numbers: String = contents.chars().filter(|c| c.is_ascii_digit()).collect();
        let titles = ["Contents", "TheMill", "TheRiver", "Maps"].iter().all(|t| contents.contains(t));
        assert!(titles && numbers == "123", "the contents list the pages by their numbers, and show none of their own: {contents}");

        // A new page in the first chapter: the maps are still without, wherever they went.
        let at = text.find("about the mill").unwrap();
        h.app.set_caret(&ctx, at, false);
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(shown(&h), [None, s("1"), s("2"), s("3"), None]);

        // Kept in the file, and in Word as sections: the contents', the story's from 1, the maps'.
        let other = h.reopened("page-numbers");
        assert_eq!(shown(&other), shown(&h));
        let docx = export::to_docx(&h.app.doc).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        let sections: Vec<&str> = xml.split("<w:sectPr>").skip(1).collect();
        assert_eq!(sections.len(), 3, "{xml}");
        assert!(sections[0].contains("rIdfooterBlank") && sections[2].contains("rIdfooterBlank"), "{xml}");
        assert!(sections[1].contains("rIdfooter\"") && sections[1].contains("<w:pgNumType w:start=\"1\"/>"), "{}", sections[1]);
        assert!(!xml.contains("continuous"), "each starts its page, after a hard break");
        assert!(zip.by_name("word/footer3.xml").is_ok());
    }

    impl Harness {
        /// Where a point of the page (in page points from its top-left corner) is on screen.
        fn on_page(&self, at: egui::Vec2) -> egui::Pos2 {
            let rect = self.app.last_page_rect;
            rect.min + at * self.app.scale_of(rect)
        }

        fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
            self.frames(1, vec![egui::Event::PointerMoved(from)], Modifiers::NONE);
            self.press_at(from, true);
            for k in 1..=6 {
                self.frames(1, vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))], Modifiers::NONE);
            }
            self.press_at(to, false);
            self.frames(3, vec![], Modifiers::NONE);
        }
    }

    #[test]
    fn a_text_box_is_written_in_moved_and_resized_and_goes_where_its_text_goes() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("A first line of the story.");
        h.click_widget("Insert");
        h.click_widget("Text box ⏵");
        h.click_widget("Shaded");
        h.frames(2, vec![], Modifiers::NONE);
        h.type_text("Set apart");
        assert_eq!(h.app.doc.boxes.len(), 1);
        let b = h.app.doc.boxes[0].clone();
        assert_eq!((b.text.as_str(), b.look), ("Set apart", model::BoxLook::Shaded));
        assert_eq!(h.text(), "A first line of the story.", "the typing went into the box");
        assert!(painted_texts(&h).iter().any(|t| t == "Set apart"));

        // A click on the story lets it go; typing goes to the story again.
        h.click_in_page(egui::vec2(5.0, 300.0));
        assert_eq!(h.app.boxes.selected, None);
        h.type_text("!");
        assert_eq!(h.text(), "A first line of the story.!");
        assert_eq!(h.app.doc.boxes[0].text, "Set apart");

        // Clicked, it is written in again, and the caret in the story stays where it was.
        let caret = h.app.caret;
        h.click_widget("Set apart");
        assert_eq!((h.app.boxes.selected, h.app.caret), (Some(b.id), caret));
        // The toolbar formats the box, not the story.
        h.click_widget("B");
        assert!(h.app.doc.boxes[0].style.bold && !h.app.typing.bold);

        // Dragged by its edge, it moves; by a handle, it grows.
        // The top edge, between the handles.
        let edge = egui::vec2(b.pos.x + b.size.x / 4.0, b.pos.y + 2.0);
        h.drag(h.on_page(edge), h.on_page(edge + egui::vec2(60.0, 200.0)));
        let moved = h.app.doc.boxes[0].clone();
        assert!((moved.pos - (b.pos + egui::vec2(60.0, 200.0))).length() < 2.0, "{:?} from {:?}", moved.pos, b.pos);
        assert_eq!(moved.size, b.size);
        let corner = moved.pos + egui::vec2(moved.size.x, h.app.doc.boxes[0].size.y.max(textbox::box_height(&h.ctx, &moved)));
        h.drag(h.on_page(corner), h.on_page(corner + egui::vec2(40.0, 30.0)));
        let grown = h.app.doc.boxes[0].clone();
        assert!((grown.size.x - (b.size.x + 40.0)).abs() < 2.0 && grown.pos == moved.pos, "{grown:?}");
        assert_eq!(h.text(), "A first line of the story.!", "the story under it was not touched");

        // Pinned to the text it lies over: pushed onto the next page, it goes along.
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 0, false);
        h.key(Key::Enter, Modifiers::COMMAND);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.boxes_on(1).count(), 1, "on the page its text went to");
        assert_eq!(h.app.doc.boxes_on(0).count(), 0);
        let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert!(squeeze(&h.app.printed_text(&ctx, 1)).ends_with("Setapart"), "printed with its page");

        // Kept in the file and in Word; Delete takes it away once it is selected.
        let other = h.reopened("text-box");
        assert_eq!(other.app.doc.boxes.len(), 1);
        let (a, c) = (&other.app.doc.boxes[0], &h.app.doc.boxes[0]);
        assert_eq!((&a.text, a.at, a.pos, a.size, &a.style, a.look), (&c.text, c.at, c.pos, c.size, &c.style, c.look));
        let docx = export::to_docx(&h.app.doc).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains("<wps:txbx>") && xml.contains(">Set apart<") && xml.contains("<wp:wrapNone/>"));
        assert_eq!(h.shown(), 1);
        h.click_widget("Set apart");
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!((h.app.boxes.selected, h.app.boxes.editing), (Some(b.id), false), "written in no more, still selected");
        h.key(Key::Delete, Modifiers::NONE);
        assert!(h.app.doc.boxes.is_empty());
        assert_eq!(squeeze(&h.text()), "Afirstlineofthestory.!", "the story keeps its text");
    }

    impl Harness {
        fn right_click_at(&mut self, pos: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
            self.frames(1, vec![egui::Event::PointerMoved(pos)], Modifiers::NONE);
            self.frames(1, vec![button(true)], Modifiers::NONE);
            self.frames(1, vec![button(false)], Modifiers::NONE);
            self.frames(2, vec![], Modifiers::NONE);
        }

        /// A new text box of the look named `look`, with `text` typed into it.
        fn new_text_box(&mut self, look: &str, text: &str) -> model::TextBox {
            self.click_widget("Insert");
            self.click_widget("Text box \u{23f5}");
            self.click_widget(look);
            self.frames(2, vec![], Modifiers::NONE);
            self.type_text(text);
            self.app.doc.boxes.last().unwrap().clone()
        }
    }

    #[test]
    fn a_right_click_anywhere_on_a_text_box_offers_its_menu_whether_written_in_or_not() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("The story.");
        // Being written in: the click lands on its text.
        let b = h.new_text_box("Simple", "Delete me");
        assert!(h.app.boxes.editing);
        h.right_click_at(h.on_page(b.pos + egui::vec2(20.0, 12.0)));
        h.click_widget("Delete text box");
        assert!(h.app.doc.boxes.is_empty(), "deleted from its text");

        // Not selected at all.
        let b = h.new_text_box("Shaded", "Me too");
        h.click_in_page(egui::vec2(5.0, 400.0));
        assert_eq!(h.app.boxes.selected, None);
        let caret = h.app.caret;
        h.right_click_at(h.on_page(b.pos + egui::vec2(20.0, 12.0)));
        h.click_widget("Shaded");
        h.right_click_at(h.on_page(b.pos + egui::vec2(20.0, 12.0)));
        h.click_widget("Delete text box");
        assert!(h.app.doc.boxes.is_empty());
        assert_eq!((h.text(), h.app.caret), ("The story.".to_owned(), caret), "the story was not touched");
    }

    #[test]
    fn a_text_box_sent_to_the_back_lies_behind_the_text_and_pictures_and_comes_to_the_front_again() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Words over the box.");
        h.key(Key::Enter, Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.insert_image_bytes(&ctx, images::test_png(200, 100, [10, 120, 200])).unwrap();
        h.frames(3, vec![], Modifiers::NONE);
        let b = h.new_text_box("Simple", "Under");
        // Lying over the first line and the picture below it, right across the writing area.
        let (origin, content) = (h.app.doc.setup.margin_origin(), h.app.doc.setup.content_size());
        h.app.doc.boxes[0].pos = origin - egui::vec2(0.0, 4.0);
        h.app.doc.boxes[0].size = egui::vec2(content.x, 120.0);
        h.click_in_page(egui::vec2(5.0, 400.0));
        assert_eq!(h.app.boxes.selected, None);

        // Painted in this order, on screen and in print: the box, the story's text, its picture.
        let order = |h: &Harness| {
            let at = |f: &dyn Fn(&egui::Shape) -> bool| h.painted.iter().position(|cs| f(&cs.shape)).unwrap();
            let text = |words: &'static str| move |s: &egui::Shape| matches!(s, egui::Shape::Text(t) if t.galley.job.text.starts_with(words));
            let picture = |s: &egui::Shape| matches!(s, egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default());
            (at(&text("Under")), at(&text("Words")), at(&picture))
        };
        let squeeze = |s: String| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let (boxed, story, picture) = order(&h);
        assert!(story < boxed && picture < boxed, "in front at first");
        let mid = h.on_page(origin + egui::vec2(content.x - 20.0, 6.0));
        h.right_click_at(mid);
        h.click_widget("Send to back");
        assert!(h.app.doc.boxes[0].behind);
        h.frames(2, vec![], Modifiers::NONE);
        let (boxed, story, picture) = order(&h);
        assert!(boxed < story && boxed < picture, "behind now: {boxed} {story} {picture}");
        let printed = squeeze(h.app.printed_text(&ctx, 0));
        assert!(printed.find("Under") < printed.find("Words"), "{printed}");

        // Behind, it leaves the story's text to the story; beside the text, it is still the box's.
        h.click_in_page(egui::vec2(10.0, 6.0));
        assert_eq!(h.app.boxes.selected, None);
        assert!(h.app.caret <= 2, "the caret went into the line over the box: {}", h.app.caret);
        h.frames(1, vec![egui::Event::PointerMoved(mid)], Modifiers::NONE);
        h.press_at(mid, true);
        h.press_at(mid, false);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.app.boxes.selected, Some(b.id));

        // Transparent, and kept so in the file and in Word.
        h.right_click_at(mid);
        h.click_widget("Transparent");
        assert!(h.app.doc.boxes[0].clear);
        let other = h.reopened("box-behind");
        assert!(other.app.doc.boxes[0].behind && other.app.doc.boxes[0].clear);
        let docx = export::to_docx(&h.app.doc).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains("behindDoc=\"1\"") && !xml.contains("FFFFFF"), "behind, without a white fill");

        // Brought to the front, it lies over them again.
        h.right_click_at(mid);
        h.click_widget("Bring to front");
        assert!(!h.app.doc.boxes[0].behind);
        h.click_in_page(egui::vec2(5.0, 400.0));
        let (boxed, story, picture) = order(&h);
        assert!(story < boxed && picture < boxed, "in front again");
        assert_eq!(squeeze(h.text()), format!("Wordsoverthebox.{}", model::IMAGE_CHAR), "the story was not touched");
    }

    /// How strongly the words `words` stand out from what was painted under them, as WCAG counts
    /// it (1: not at all, 21: black on white).
    /// The colour at the bottom left of the desk as last painted.
    fn desk_painted(h: &Harness) -> egui::Color32 {
        let desk = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Mesh(m) if m.vertices.len() == 4 && m.vertices[3].pos.x >= h.width - 1.0 => Some(m.vertices[2].color),
            _ => None,
        });
        desk.expect("the desk")
    }

    #[test]
    fn a_theme_picked_in_the_page_menu_washes_over_the_desk_and_is_kept_for_next_time() {
        let dir = std::env::temp_dir().join(format!("caprice-theme-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut h = Harness::new();
        h.app.themes = theme::Themes::kept_in(Some(dir.join("theme.json")));
        h.frames(3, vec![], Modifiers::NONE);
        let (from, to) = (theme::Theme::Midnight.palette().desk, theme::Theme::Lagoon.palette().desk);
        assert_eq!(desk_painted(&h), from);
        h.click_widget("Page");
        h.click_widget("Midnight Ink ⏵");
        h.click_widget("Lagoon");
        h.wait(0.25);
        let midway = desk_painted(&h);
        assert!(midway != from && midway != to, "the new desk fades in: {midway:?}");
        h.wait(1.0);
        assert_eq!(desk_painted(&h), to);
        assert_eq!(theme::pal(), theme::Theme::Lagoon.palette(), "the docks and windows too");

        let mut again = Harness::new();
        again.app.themes = theme::Themes::kept_in(Some(dir.join("theme.json")));
        again.frames(2, vec![], Modifiers::NONE);
        assert_eq!(desk_painted(&again), to, "the next time Caprice opens");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_theme_menu_shows_the_classic_themes_or_the_magic_ones_as_its_switch_says() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        // What the gallery offers, leaving out the theme in use, whose name is on the menu's button too.
        let offered = |h: &Harness| theme::Theme::ALL.into_iter().filter(|&t| t != h.app.themes.theme && h.painted_at(t.name()).is_some()).collect::<Vec<_>>();
        let classic: Vec<theme::Theme> = theme::Theme::ALL.into_iter().filter(|&t| !t.magic() && t != theme::Theme::Midnight).collect();
        let magic: Vec<theme::Theme> = theme::Theme::ALL.into_iter().filter(|t| t.magic()).collect();
        h.click_widget("Page");
        h.click_widget("Midnight Ink ⏵");
        assert_eq!(offered(&h), classic, "those of the theme in use, the classic ones");
        h.click_widget("Magic");
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(offered(&h), magic, "switched, the magic ones");
        h.click_widget("Magic Forest");
        h.wait(1.0);
        assert_eq!(h.app.themes.theme, theme::Theme::Forest);
        h.click_widget("Classic");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(offered(&h).iter().all(|t| !t.magic()) && h.painted_at("Lagoon").is_some(), "and back");
    }

    #[test]
    fn the_docks_stay_readable_in_every_theme() {
        let mut h = Harness::new();
        for t in theme::Theme::ALL {
            let ctx = h.ctx.clone();
            h.app.themes.choose(&ctx, t);
            h.wait(1.0);
            assert!(painted_contrast(&h, "Page") >= 4.5, "{t:?}: a tool's name");
            assert!(painted_contrast(&h, "Page 1 of 1") >= 3.0, "{t:?}: the page bar");
        }
        // And a theme of one's own, whose colours come from its picture.
        in_own_theme(&mut h, own::TEMPLATE, 0.0);
        assert!(painted_contrast(&h, "Page") >= 4.5, "own: a tool's name");
        assert!(painted_contrast(&h, "Page 1 of 1") >= 3.0, "own: the page bar");
    }

    /// A desk that does not move: a sky and nothing else.
    const STILL_DESK: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1600 900"><g id="desk"><rect width="1600" height="900" fill="#234"/></g></svg>"##;

    /// The template, imported as a theme of one's own and chosen, its picture on the desk; what
    /// brings a title comes at `odds`.
    fn in_own_theme(h: &mut Harness, svg: &str, odds: f64) {
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.import_theme_svg(&ctx, svg.to_owned(), "Mine".into());
        h.frames_until("the theme", |a| a.themes.theme == theme::Theme::Own);
        h.app.workshop.report = None;
        h.app.eggs.odds = Some(odds);
        h.frames_until("the theme read", |a| a.eggs.own.seen.is_some());
        h.wait(1.0);
    }

    /// Frames until the theme of one's own's picture is rendered: in a debug build, with every test
    /// rendering at once, that can take seconds.
    fn until_own_picture(h: &mut Harness) {
        let since = std::time::Instant::now();
        while !h.app.eggs.own.seen.as_ref().is_some_and(|s| s.shown) {
            assert!(since.elapsed().as_secs() < 60, "no picture");
            h.frames(1, vec![], Modifiers::NONE);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn own_seen(h: &Harness) -> eggs::own::Seen {
        h.app.eggs.own.seen.clone().expect("the theme of one's own is drawn")
    }

    #[test]
    fn a_theme_of_one_s_own_is_imported_chosen_and_kept_for_next_time() {
        let dir = std::env::temp_dir().join(format!("caprice-own-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Moonlit_bay.svg");
        std::fs::write(&file, own::TEMPLATE).unwrap();
        let mut h = Harness::new();
        h.app.themes = theme::Themes::kept_in(Some(dir.join("theme.json")));
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.import_theme(&ctx, &file);
        h.frames_until("the theme", |a| a.themes.theme == theme::Theme::Own);
        let report = h.app.workshop.report.as_ref().expect("a report");
        assert!(report.added && report.problems.is_empty() && report.name == "Moonlit Bay", "named as its settings say");
        assert!(report.found.iter().any(|f| f.contains("moving parts")) && report.found.iter().any(|f| f.contains("8 stages")), "{:?}", report.found);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Theme added").is_some(), "a window says so");
        h.click_widget("OK");
        assert!(h.app.workshop.report.is_none());
        until_own_picture(&mut h);
        h.wait(1.0);
        let palette = h.app.themes.palette();
        assert_eq!(theme::pal(), palette, "its colours around the page");
        assert_ne!(palette, theme::Theme::Midnight.palette());
        assert!(own_seen(&h).moving >= 10, "its parts move: {}", own_seen(&h).moving);

        let mut again = Harness::new();
        again.app.themes = theme::Themes::kept_in(Some(dir.join("theme.json")));
        again.frames(2, vec![], Modifiers::NONE);
        assert_eq!((again.app.themes.theme, again.app.themes.name()), (theme::Theme::Own, "Moonlit Bay".to_owned()), "the next time Caprice opens");
        assert_eq!(theme::pal(), palette);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_drawing_whose_desk_does_not_move_is_not_added_and_a_window_says_why() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.import_theme_svg(&ctx, STILL_DESK.to_owned(), "Still".into());
        h.frames_until("a report", |a| a.workshop.report.is_some());
        let report = h.app.workshop.report.as_ref().unwrap();
        assert!(!report.added && report.problems.iter().any(|p| p.contains("must move")), "{:?}", report.problems);
        assert_eq!(h.app.themes.theme, theme::Theme::Midnight, "the theme in use stays");
        assert!(h.app.themes.own.entries.is_empty(), "nothing on the shelf");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Theme not added").is_some());
        h.click_widget("How to make one");
        assert!(h.app.workshop.guide && h.app.workshop.report.is_none(), "the guide, in place of the report");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Make a theme of your own").is_some());
    }

    #[test]
    fn a_theme_of_one_s_own_covers_the_whole_desk_whatever_the_window_s_shape() {
        for (w, ht) in [(1240.0, 900.0), (1900.0, 640.0), (700.0, 1100.0)] {
            let mut h = Harness::new();
            (h.width, h.height) = (w, ht);
            in_own_theme(&mut h, own::TEMPLATE, 0.0);
            let desk = own_seen(&h).desk;
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, ht));
            assert!(desk.contains_rect(window), "{w}×{ht}: {desk:?}");
            assert!((desk.bottom() - ht).abs() < 1.0, "{w}×{ht}: held at its foot: {desk:?}");
            assert!((desk.width() / desk.height() - 1920.0 / 1080.0).abs() < 0.01, "{w}×{ht}: never stretched");
        }
    }

    #[test]
    fn in_a_theme_of_one_s_own_each_page_grows_a_stage_and_the_next_chapter_finishes_the_piece() {
        let mut h = Harness::new();
        in_own_theme(&mut h, own::TEMPLATE, 0.0);
        assert_eq!(own_seen(&h).pieces.iter().map(|p| p.1).collect::<Vec<_>>(), [1], "a stage for the first page");
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&SENTENCE.repeat(220));
        let pages = h.app.doc.pages();
        assert!((4..8).contains(&pages), "pages, fewer than the stages: {pages}");
        h.frames(10, vec![], Modifiers::NONE);
        assert!(own_seen(&h).pieces[0].1 < pages, "each stage comes in sight");
        let mut lit = false;
        for _ in 0..(eggs::own::STEP * 60.0) as usize * (pages + 1) {
            h.frames(1, vec![], Modifiers::NONE);
            lit |= own_seen(&h).coming.is_some();
        }
        assert!(lit, "out of a little light");
        let built = own_seen(&h).pieces[0];
        assert_eq!(built.1, pages.min(8), "a stage a page");
        assert!(built.2 == 0.0 && beside_the_page(&h, built.0), "beside the page, not finished while its chapter is written: {built:?}");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        h.frames((eggs::own::FINISH * 60.0 * 0.4) as usize, vec![], Modifiers::NONE);
        let seen = own_seen(&h);
        assert!(seen.pieces.len() == 2 && seen.pieces[0].2 > 0.0 && seen.pieces[0].2 < 1.0, "finishing: {:?}", seen.pieces);
        h.frames((eggs::own::FINISH * 60.0) as usize, vec![], Modifiers::NONE);
        let seen = own_seen(&h);
        assert_eq!((seen.pieces[0].1, seen.pieces[0].2), (8, 1.0), "finished whole, though its chapter had fewer pages than stages");
        assert_eq!((seen.pieces[1].1, seen.pieces[1].2), (1, 0.0), "the new chapter's begun");
        assert!(beside_the_page(&h, seen.pieces[1].0) && seen.pieces[1].0 != seen.pieces[0].0, "in a place of its own");

        // Picked again, it shows the story as it stands at once.
        let ctx = h.ctx.clone();
        let id = h.app.themes.own_id.clone().unwrap();
        h.app.themes.choose(&ctx, theme::Theme::Snow);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.eggs.own.seen.is_none(), "nothing of it in another theme");
        h.app.themes.choose_own(&ctx, &id);
        h.frames_until("its pieces", |a| a.eggs.own.seen.as_ref().is_some_and(|s| s.pieces.len() == 2));
        let seen = own_seen(&h);
        assert!(seen.pieces[0].1 == 8 && seen.pieces[0].2 == 1.0 && seen.coming.is_none(), "{:?}", seen.pieces);
    }

    /// A beach where a coconut falls where it is drawn for every page of the story, three of them,
    /// and a crab comes out once all three lie there.
    const BEACH: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1600 900">
        <metadata id="caprice">{"growth": {"layout": "drawn", "arrive": "fall"}}</metadata>
        <g id="desk"><rect width="1600" height="900" fill="#7cd"/><rect y="700" width="1600" height="200" fill="#ec9"/>
            <g id="move-drift-1"><ellipse cx="200" cy="100" rx="80" ry="20" fill="#fff"/></g>
            <g id="move-drift-2"><ellipse cx="1400" cy="150" rx="80" ry="20" fill="#fff"/></g></g>
        <g id="piece">
            <circle id="stage-1" cx="100" cy="800" r="15" fill="#753"/>
            <circle id="stage-2" cx="140" cy="810" r="15" fill="#753"/>
            <circle id="stage-3" cx="1450" cy="805" r="15" fill="#753"/>
            <g id="done"><ellipse cx="1500" cy="830" rx="20" ry="10" fill="#e43"/></g>
        </g></svg>"##;

    #[test]
    fn in_a_theme_drawn_in_place_a_stage_falls_where_it_is_drawn_for_every_page_of_the_story() {
        let mut h = Harness::new();
        in_own_theme(&mut h, BEACH, 0.0);
        let seen = own_seen(&h);
        assert_eq!(seen.pieces.len(), 1, "one for the whole story");
        let (rect, shown, done) = seen.pieces[0];
        // Where it is drawn: from the first coconut's left to the crab's right, on the picture.
        let at = |x: f32, y: f32| seen.desk.lerp_inside(egui::vec2(x / 1600.0, y / 900.0));
        assert!(rect.left() < at(85.0, 0.0).x + 2.0 && rect.left() > at(70.0, 0.0).x && rect.right() > at(1520.0, 0.0).x - 2.0, "{rect:?} {:?}", seen.desk);
        assert!((rect.bottom() - at(0.0, 840.0).y).abs() < 6.0, "{rect:?}");
        assert_eq!((shown, done), (1, 0.0), "a coconut for the first page");
        h.type_text(&SENTENCE.repeat(90));
        assert_eq!(h.app.doc.pages(), 2);
        let mut highest = f32::MAX;
        for _ in 0..(eggs::own::STEP * 60.0) as usize + 10 {
            h.frames(1, vec![], Modifiers::NONE);
            highest = highest.min(own_seen(&h).coming.map_or(f32::MAX, |p| p.y));
        }
        assert!(highest < at(0.0, 810.0).y - h.height * 0.2, "falling from above: {highest}");
        assert_eq!(own_seen(&h).pieces[0].1, 2, "a coconut more for the next page");
        // A new chapter is no new beach: its pages count on.
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&SENTENCE.repeat(90));
        assert!(h.app.doc.pages() >= 3);
        h.frames((eggs::own::STEP * 60.0) as usize * 3, vec![], Modifiers::NONE);
        let seen = own_seen(&h);
        assert_eq!(seen.pieces.len(), 1);
        assert_eq!((seen.pieces[0].1, seen.pieces[0].2), (3, 1.0), "all three, and the crab out once they lie there");
    }

    /// Two palms swaying, each with three coconuts drawn on its crown; a chapter's coconuts grow on
    /// a palm at random, and fall to the sand when the next chapter begins.
    const PALMS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1600 900">
        <metadata id="caprice">{"growth": {"layout": "drawn", "each": "chapter", "order": "random", "arrive": "grow", "finish": "fall", "ground": 860}}</metadata>
        <g id="desk"><rect width="1600" height="900" fill="#7cd"/><rect y="760" width="1600" height="140" fill="#ec9"/>
            <g id="move-sway-1-200-850"><rect x="190" y="450" width="20" height="400" fill="#853"/><ellipse cx="200" cy="440" rx="110" ry="40" fill="#3a5"/>
                <g id="piece-1"><circle id="stage-1" cx="180" cy="480" r="14" fill="#642"/><circle id="stage-2" cx="200" cy="490" r="14" fill="#642"/><circle id="stage-3" cx="220" cy="480" r="14" fill="#642"/></g></g>
            <g id="move-sway-2-1400-850"><rect x="1390" y="450" width="20" height="400" fill="#853"/><ellipse cx="1400" cy="440" rx="110" ry="40" fill="#3a5"/></g></g>
        <g id="piece-2"><circle id="stage-1" cx="1380" cy="480" r="14" fill="#642"/><circle id="stage-2" cx="1400" cy="490" r="14" fill="#642"/><circle id="stage-3" cx="1420" cy="480" r="14" fill="#642"/></g>
    </svg>"##;

    #[test]
    fn coconuts_grow_on_a_chapter_s_palm_sway_with_it_and_fall_to_the_sand_when_the_next_begins() {
        let mut h = Harness::new();
        in_own_theme(&mut h, PALMS, 0.0);
        until_own_picture(&mut h);
        let seen = own_seen(&h);
        assert_eq!(seen.riding, 1, "drawn on the palm or over it, they sway with it");
        let first = seen.pieces[0].0;
        let on_a_palm = |r: egui::Rect| [200.0, 1400.0].iter().any(|&x| (r.center().x - seen.desk.lerp_inside(egui::vec2(x / 1600.0, 0.0)).x).abs() < 40.0);
        assert!(on_a_palm(first), "where it is drawn: {first:?}");
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&SENTENCE.repeat(90));
        h.frames((eggs::own::STEP * 60.0) as usize * 3, vec![], Modifiers::NONE);
        assert_eq!(own_seen(&h).pieces[0].1, 2, "a coconut a page");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        h.frames((eggs::own::FINISH * 60.0) as usize + 10, vec![], Modifiers::NONE);
        let seen = own_seen(&h);
        assert_eq!((seen.fallen, seen.pieces[0].1, seen.pieces[0].2), (2, 0, 1.0), "the first palm's coconuts on the sand, none left on it");
        assert!(on_a_palm(seen.pieces[1].0) && seen.pieces[1].0 != first, "the next chapter has the other palm: {:?}", seen.pieces);
        assert_eq!(seen.pieces[1].1, 1, "growing its first coconut");
    }

    #[test]
    fn a_theme_of_one_s_own_brings_a_new_chapter_title_with_its_carrier() {
        let mut h = Harness::new();
        in_own_theme(&mut h, own::TEMPLATE, 1.0);
        h.frames_until("the carrier", |a| a.eggs.own.carrier_ready());
        chapter_one(&mut h);
        let lift = h.app.eggs.lift.expect("the gull brings the title");
        assert!(matches!(lift.by, eggs::Carrier::Own { .. }));
        h.frames(30, vec![], Modifiers::NONE);
        let page = h.app.last_page_rect;
        let ctx = h.ctx.clone();
        let (by, p, _) = h.app.lifting(&ctx, 0).expect("on its way");
        let place = h.app.eggs.place.expect("where the title goes");
        let shapes = h.app.eggs.own.carrier(by, p, place, page, h.app.eggs.desk, h.time);
        assert!(!shapes.is_empty(), "drawn");
        let ctx = h.ctx.clone();
        let plain = h.app.pdf(&ctx, 0..=0).unwrap();
        h.frames(400, vec![], Modifiers::NONE);
        assert!(h.app.eggs.lift.is_none(), "gone again");
        let ctx = h.ctx.clone();
        assert!(h.app.pdf(&ctx, 0..=0).unwrap() == plain, "print shows nothing of it");
    }

    #[test]
    fn print_shows_nothing_of_a_theme_of_one_s_own() {
        let mut h = Harness::new();
        chapter_one(&mut h);
        let ctx = h.ctx.clone();
        let plain = h.app.pdf(&ctx, 0..=0).unwrap();
        let mut g = Harness::new();
        in_own_theme(&mut g, own::TEMPLATE, 0.0);
        chapter_one(&mut g);
        g.frames(70, vec![], Modifiers::NONE);
        assert!(!own_seen(&g).pieces.is_empty());
        let ctx = g.ctx.clone();
        assert!(g.app.pdf(&ctx, 0..=0).unwrap() == plain);
    }

    use eggs::program::Event;
    const FIREFLIES: &[u8] = include_bytes!("../tests/fixtures/fireflies.wasm");
    const ECHO: &[u8] = include_bytes!("../tests/fixtures/echo.wasm");

    /// A theme program put on the shelf and chosen, its first frame drawn (or it stopped); what
    /// brings a title comes at `odds`.
    fn in_program_theme(h: &mut Harness, module: &[u8], odds: f64) -> String {
        h.frames(3, vec![], Modifiers::NONE);
        let id = h.app.themes.own.add_program("Fireflies", "", Default::default(), module, None).unwrap();
        let ctx = h.ctx.clone();
        h.app.themes.choose_own(&ctx, &id);
        h.app.eggs.odds = Some(odds);
        h.frames_until("the program's first frame", |a| a.eggs.program.seen.as_ref().is_some_and(|s| s.frames > 0 || s.stopped.is_some()));
        id
    }

    fn program_seen(h: &Harness) -> eggs::program::Seen {
        h.app.eggs.program.seen.clone().expect("the program theme is drawn")
    }

    /// The fireflies' shapes besides their lights: the sky, the meadow, two for each jar and thirty
    /// fireflies.
    fn fireflies_without_lights(jars: usize) -> usize {
        2 + 2 * jars + 30
    }

    #[test]
    fn a_program_theme_draws_the_desk_and_lights_a_light_in_the_chapter_s_jar_for_each_page() {
        let mut h = Harness::new();
        in_program_theme(&mut h, FIREFLIES, 0.0);
        h.frames(5, vec![], Modifiers::NONE);
        assert_eq!(program_seen(&h).desk, fireflies_without_lights(1) + 1, "a jar, a light for its page");
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(160));
        let pages = h.app.doc.pages();
        assert!(pages >= 3, "pages: {pages}");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(program_seen(&h).desk < fireflies_without_lights(1) + pages, "the new lights come one after another");
        h.frames(200, vec![], Modifiers::NONE);
        let seen = program_seen(&h);
        assert_eq!(seen.desk, fireflies_without_lights(1) + pages, "a light a page");
        assert!(seen.frames > 200 && seen.stopped.is_none() && seen.over == 0, "{seen:?}");
    }

    #[test]
    fn a_program_theme_picked_shows_the_story_as_it_stands_at_once() {
        let mut h = Harness::new();
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(160));
        let pages = h.app.doc.pages();
        in_program_theme(&mut h, FIREFLIES, 0.0);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(program_seen(&h).desk, fireflies_without_lights(1) + pages, "every light there, none coming");
    }

    #[test]
    fn a_program_theme_hears_each_chapter_grow_and_begin_and_a_click_on_the_desk() {
        let mut h = Harness::new();
        in_program_theme(&mut h, ECHO, 0.0);
        let heard = |h: &Harness, k: u8| -> Vec<egui::Pos2> {
            h.app.eggs.program.drawn().desk.iter().filter_map(|s| match s {
                egui::Shape::Circle(c) if c.fill.r() == k => Some(c.center),
                _ => None,
            }).collect()
        };
        assert_eq!(heard(&h, 10).len(), 1, "fresh, once, when picked");
        let told = |h: &Harness| h.app.eggs.program.told.clone();
        assert_eq!(told(&h), [Event::Fresh], "only that");
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(SENTENCE);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&SENTENCE.repeat(150));
        h.frames(4, vec![], Modifiers::NONE);
        let garden = h.app.doc.garden.clone();
        assert!(garden.len() == 2 && garden[1] >= 2, "{garden:?}");
        let after = told(&h)[1..].to_vec();
        assert_eq!(after.iter().filter(|e| matches!(e, Event::Begun(_))).collect::<Vec<_>>(), [&Event::Begun(1)], "the second chapter begun, told once: {after:?}");
        let grown = |k: u32| after.iter().filter_map(|e| match e { Event::Grown { chapter, pages } if *chapter == k => Some(*pages), _ => None }).collect::<Vec<_>>();
        assert_eq!(grown(1).last(), Some(&garden[1]), "its pages, as they grew: {after:?}");
        assert!(grown(1).windows(2).all(|w| w[0] < w[1]), "each told once");
        // A click on the desk beside the page, told where it is as the theme lays out (at the
        // fitting zoom, here the zoom it is at); a click on the page is not the theme's.
        let page = h.app.last_page_rect;
        let at = egui::pos2(page.left() / 2.0, page.center().y);
        h.press_at(at, true);
        h.press_at(at, false);
        h.click_in_page(egui::vec2(20.0, 20.0));
        h.frames(2, vec![], Modifiers::NONE);
        let clicked: Vec<egui::Pos2> = told(&h).iter().filter_map(|e| match e { Event::Clicked(p) => Some(*p), _ => None }).collect();
        assert_eq!(clicked.len(), 1, "told once: {clicked:?}");
        assert!((clicked[0] - at).length() < 1.0, "where it was clicked: {clicked:?}, {at:?}");
        assert!(heard(&h, 13).is_empty() || heard(&h, 13)[0] == clicked[0]);
    }

    #[test]
    fn a_program_theme_brings_a_new_chapter_title_with_its_carrier() {
        let mut h = Harness::new();
        in_program_theme(&mut h, FIREFLIES, 1.0);
        h.frames(3, vec![], Modifiers::NONE);
        chapter_one(&mut h);
        let lift = h.app.eggs.lift.expect("the big firefly brings the title");
        assert!(matches!(lift.by, eggs::Carrier::Program { .. }));
        h.frames(30, vec![], Modifiers::NONE);
        assert!(program_seen(&h).over > 0, "it draws its carrier over the page");
        let ctx = h.ctx.clone();
        let (by, p, _) = h.app.lifting(&ctx, 0).expect("on its way");
        let place = h.app.eggs.place.expect("where the title goes");
        assert!(h.app.title_offset(by, p, place, h.app.last_page_rect).length() > 10.0, "the title hangs where the program holds it");
        h.frames(400, vec![], Modifiers::NONE);
        assert!(h.app.eggs.lift.is_none() && program_seen(&h).over == 0, "gone again");
    }

    #[test]
    fn print_shows_nothing_of_a_program_theme() {
        let mut h = Harness::new();
        chapter_one(&mut h);
        let ctx = h.ctx.clone();
        let plain = h.app.pdf(&ctx, 0..=0).unwrap();
        let mut g = Harness::new();
        in_program_theme(&mut g, FIREFLIES, 1.0);
        chapter_one(&mut g);
        g.frames(30, vec![], Modifiers::NONE);
        assert!(program_seen(&g).desk > 0 && program_seen(&g).over > 0 && g.app.eggs.lift.is_some());
        let ctx = g.ctx.clone();
        assert!(g.app.pdf(&ctx, 0..=0).unwrap() == plain);
    }

    const SNOW: &[u8] = include_bytes!("../tests/fixtures/snow.wasm");
    const VINEYARD: &[u8] = include_bytes!("../tests/fixtures/vineyard.wasm");

    /// A shape as the comparisons of the built-in themes and their ports see it: what kind it is,
    /// its points and their colours, its width or radius, and a mesh's triangles. A rectangle is the
    /// polygon of its corners; a mesh without triangles draws nothing (the built-in Vineyard keeps
    /// one for the leaves fallen from a stretch before any has).
    #[derive(Debug)]
    struct Outline {
        kind: &'static str,
        points: Vec<egui::Pos2>,
        colors: Vec<egui::Color32>,
        size: f32,
        triangles: Vec<u32>,
    }

    fn outline(shape: &egui::Shape) -> Option<Outline> {
        use egui::Shape;
        let solid = |c: &egui::epaint::ColorMode| match c {
            egui::epaint::ColorMode::Solid(c) => *c,
            _ => panic!("a line of one colour"),
        };
        let o = |kind, points, colors, size| Some(Outline { kind, points, colors, size, triangles: Vec::new() });
        match shape {
            Shape::Noop => None,
            Shape::Circle(c) => o("circle", vec![c.center], vec![c.fill], c.radius),
            Shape::Rect(r) => o("polygon", vec![r.rect.left_top(), r.rect.right_top(), r.rect.right_bottom(), r.rect.left_bottom()], vec![r.fill], 0.0),
            Shape::Path(p) if p.fill != egui::Color32::TRANSPARENT => o("polygon", p.points.clone(), vec![p.fill], 0.0),
            Shape::Path(p) => o(if p.closed { "closed line" } else { "line" }, p.points.clone(), vec![solid(&p.stroke.color)], p.stroke.width),
            Shape::LineSegment { points, stroke } => o("segment", points.to_vec(), vec![stroke.color], stroke.width),
            Shape::Mesh(m) if m.indices.is_empty() => None,
            Shape::Mesh(m) => Some(Outline {
                kind: "mesh",
                points: m.vertices.iter().map(|v| v.pos).collect(),
                colors: m.vertices.iter().map(|v| v.color).collect(),
                size: 0.0,
                triangles: m.indices.clone(),
            }),
            other => panic!("no magic theme draws {other:?}"),
        }
    }

    /// How far apart two frames' shapes are at most: in points (here pixels), and in a colour's
    /// part (of 255).
    #[derive(Default, Debug)]
    struct Apart {
        shapes: usize,
        at: f32,
        color: u8,
    }

    /// Whether a built-in theme's frame and its port's draw the same shapes, in the same order, and
    /// how far apart they are; at the first that differs in kind or count, why.
    fn apart(built: &[egui::Shape], port: &[egui::Shape]) -> Result<Apart, String> {
        let (a, b): (Vec<Outline>, Vec<Outline>) = (built.iter().filter_map(outline).collect(), port.iter().filter_map(outline).collect());
        let mut d = Apart { shapes: a.len(), ..Apart::default() };
        for (k, (a, b)) in a.iter().zip(&b).enumerate() {
            if a.kind != b.kind || a.points.len() != b.points.len() || a.triangles != b.triangles {
                return Err(format!("shape {k} of {}: {a:?}\nthe port's: {b:?}", d.shapes));
            }
            let at = a.points.iter().zip(&b.points).map(|(p, q)| p.distance(*q)).fold((a.size - b.size).abs(), f32::max);
            let color = a.colors.iter().zip(&b.colors).flat_map(|(p, q)| (0..4).map(move |i| p[i].abs_diff(q[i]))).max().unwrap_or(0);
            (d.at, d.color) = (d.at.max(at), d.color.max(color));
        }
        if a.len() != b.len() {
            return Err(format!("{} shapes, the port {}: the first left over {:?}", a.len(), b.len(), a.get(b.len()).or(b.get(a.len()))));
        }
        Ok(d)
    }

    /// A built-in magic theme drawn by Caprice and by its port to a theme program (`themes/snow`,
    /// `themes/vineyard`), side by side: two apps given the same story, window and keys at the same
    /// moments, both keeping what they paint.
    struct Twins<T> {
        built: Harness,
        port: Harness,
        /// How many shapes the port puts in the window every frame.
        window: usize,
        /// What the built-in theme drew in each frame compared, as `look` sees it.
        look: fn(&App) -> T,
        seen: Vec<T>,
        /// How far apart the frames compared were at most, and at which zooms.
        worst: Apart,
        zooms: Vec<f32>,
    }

    impl<T> Twins<T> {
        fn new(theme: theme::Theme, module: &[u8], window: usize, look: fn(&App) -> T) -> Twins<T> {
            let (mut built, mut port) = (Harness::new(), Harness::new());
            for h in [&mut built, &mut port] {
                h.app.story_id = "a story".into();
                h.app.eggs.painted = Some(Vec::new());
                h.frames(3, vec![], Modifiers::NONE);
            }
            let ctx = built.ctx.clone();
            built.app.themes.choose(&ctx, theme);
            let id = port.app.themes.own.add_program(theme.name(), "", Default::default(), module, None).unwrap();
            let ctx = port.ctx.clone();
            port.app.themes.choose_own(&ctx, &id);
            let mut s = Twins { built, port, window, look, seen: Vec::new(), worst: Apart::default(), zooms: Vec::new() };
            s.both(|h| {
                h.app.eggs.odds = Some(0.0);
                h.wait(1.0);
            });
            s
        }

        fn both(&mut self, f: impl Fn(&mut Harness)) {
            f(&mut self.built);
            f(&mut self.port);
        }

        /// `n` frames, `step` seconds apart, each of the built-in theme's compared with the port's
        /// next: a program's shapes are a frame behind (R36), so the port draws in each frame what
        /// the built-in drew in the one before.
        fn compare(&mut self, n: usize, step: f64) {
            for _ in 0..n {
                let was = self.built.app.eggs.painted.clone().unwrap();
                self.seen.push((self.look)(&self.built.app));
                self.both(|h| {
                    h.time += step - 1.0 / 60.0;
                    h.frames(1, vec![], Modifiers::NONE);
                });
                let shown = program_seen(&self.port);
                assert!(shown.stopped.is_none() && shown.window == self.window, "the port plays, {} shapes in the window: {shown:?}", self.window);
                let now = self.port.app.eggs.painted.clone().unwrap();
                let d = apart(&was, &now).unwrap_or_else(|why| panic!("frame {} not the same: {why}", self.seen.len()));
                assert!(d.at < 0.1 && d.color <= 1, "frame {}: within a tenth of a pixel and a shade: {d:?}", self.seen.len());
                let z = self.built.app.zoom / self.built.app.fitting_zoom(self.built.app.eggs.desk);
                if !self.zooms.iter().any(|w| (w - z).abs() < 0.05) {
                    self.zooms.push(z);
                }
                self.worst = Apart { shapes: self.worst.shapes.max(d.shapes), at: self.worst.at.max(d.at), color: self.worst.color.max(d.color) };
            }
        }

        /// A chapter begun, and pages of it written.
        fn chapter(&mut self, title: &'static str, sentences: usize) {
            self.both(|h| {
                if title == "Chapter One" {
                    chapter_one(h);
                } else {
                    h.key(Key::Enter, Modifiers::NONE);
                    h.type_text(title);
                    h.pick_style("Chapter");
                }
                h.key(Key::Enter, Modifiers::NONE);
                h.type_text(&SENTENCE.repeat(sentences));
            });
        }

        /// Zoomed in, and out further than the fitting zoom, writing on: the theme's ground nearer
        /// and further, what is in the window as it was; `n` frames compared at each.
        fn zoomed(&mut self, n: usize) {
            for (key, times) in [(Key::Equals, 4), (Key::Minus, 7)] {
                self.both(|h| {
                    // A press a frame, as a writer's quick presses come.
                    for _ in 0..times {
                        let e = egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
                        h.frames(1, vec![e], Modifiers::COMMAND);
                    }
                    h.wait(1.0);
                    h.type_text(&SENTENCE.repeat(40));
                });
                self.compare(n, 0.1);
            }
            assert!(self.zooms.iter().any(|&z| z > 1.4) && self.zooms.iter().any(|&z| z < 0.8), "zoomed in and out: {:?}", self.zooms);
        }

        /// Other windows, the page bar along the foot of the desk and at its side. (While the size
        /// of things follows the window's, over a moment, the port's shapes are zoomed about where
        /// the ground is a frame later than they were laid out for: not compared.) `n` frames
        /// compared in each.
        fn windows(&mut self, n: usize) {
            for (width, height, side) in [(900.0, 640.0, ui::BarSide::Bottom), (1700.0, 1000.0, ui::BarSide::Right), (1240.0, 900.0, ui::BarSide::Left)] {
                // A tenth of a second a frame, the most the size of things follows by in one.
                self.both(|h| {
                    (h.width, h.height) = (width, height);
                    h.app.bar.side = side;
                    for _ in 0..8 {
                        h.time += 0.1;
                        h.frames(1, vec![], Modifiers::NONE);
                    }
                });
                self.compare(n, 0.25);
            }
        }

        fn said(&self, what: &str) {
            eprintln!("{what}: compared {} frames of up to {} shapes, zoomed {:?}: at most {} points and {} of 255 apart", self.seen.len(), self.worst.shapes, self.zooms, self.worst.at, self.worst.color);
        }
    }

    #[test]
    fn the_magic_snow_as_a_program_draws_what_the_built_in_one_draws_frame_by_frame() {
        let mut s = Twins::new(theme::Theme::Snow, SNOW, 140, |a| a.eggs.snow.clone().expect("the built-in Snow drawn"));
        s.compare(3, 1.0 / 60.0);
        // A chapter of a few pages: a block cut out of the lake for each, rising and floating onto
        // the igloo, compared all the way.
        s.chapter("Chapter One", 120);
        s.compare(40, 0.1);
        let coming = s.seen.iter().filter(|h| h.coming.is_some()).count();
        assert!(coming > 20, "blocks on their way: {coming}");
        // The next chapter begun: the igloo before finished, its bricks dropping in, its tunnel
        // built and its light coming on.
        s.chapter("Chapter Two", 60);
        s.compare(65, 0.1);
        let (finishing, lit) = (s.seen.iter().filter(|h| h.finishing).count(), s.seen.iter().map(|h| h.lit).max());
        assert!(finishing > 50 && lit == Some(1), "the igloo finished and lit: {finishing} {lit:?}");
        // Zoomed in and out, the hillside nearer and further, the snow still falling in the window;
        // other windows and bars.
        s.zoomed(30);
        s.windows(10);
        s.said("the Snow");
    }

    /// The Magic Vineyard drawn by Caprice and by its port, side by side (`Twins`), and what the
    /// built-in drew in each frame compared, with how many pages its newest chapter had.
    fn vineyards() -> Twins<(eggs::vineyard::Seen, usize)> {
        let look = |a: &App| (a.eggs.vineyard.clone().expect("the built-in Vineyard drawn"), a.doc.garden.last().map_or(0, |&p| p as usize));
        Twins::new(theme::Theme::Vineyard, VINEYARD, 0, look)
    }

    // The Vineyard's comparison is two tests, run side by side: each of its frames is ten times the
    // Snow's to draw and compare.
    #[test]
    fn the_magic_vineyard_as_a_program_grows_and_turns_as_the_built_in_one_frame_by_frame() {
        let mut s = vineyards();
        s.compare(3, 1.0 / 60.0);
        // A chapter of a few pages: a bunch for each, swelling green and ripening purple one after
        // another, compared all the way.
        s.chapter("Chapter One", 300);
        s.compare(36, 0.1);
        let ripe: Vec<usize> = s.seen.iter().map(|(v, _)| v.plots.last().map_or(0, |p| p.1)).collect();
        let ripening = s.seen.iter().zip(&ripe).filter(|((_, pages), ripe)| *ripe < pages).count();
        let mut counts = ripe.clone();
        counts.dedup();
        assert!(counts.len() >= 2 && ripening > 25, "bunches ripening a page at a time: {counts:?}, {ripening} frames");
        // The next chapter begun: the stretch before turning gold and red, its leaves letting go one
        // after another and lying in the grass, over the whole of its turning.
        s.chapter("Chapter Two", 60);
        s.compare(20, 0.9);
        let turning = s.seen.iter().filter(|(v, _)| v.turning.is_some()).count();
        let (falling, fallen) = (s.seen.iter().map(|(v, _)| v.falling).max(), s.seen.iter().map(|(v, _)| v.fallen).max());
        assert!(turning > 15 && falling > Some(0) && fallen == Some(12), "the stretch before turned, its leaves fallen: {turning} {falling:?} {fallen:?}");
        // A murmuration of starlings, from before it comes until it has gone.
        let every = eggs::vineyard::FLOCK_EVERY as f64;
        let wait = (every - eggs::vineyard::FLOCK as f64 - 1.0 - s.built.time).rem_euclid(every);
        s.both(|h| h.time += wait);
        s.compare(10, 2.6);
        let birds = s.seen.iter().map(|(v, _)| v.birds).max();
        assert!(birds > Some(100), "the starlings in the sky: {birds:?}");
        s.said("the Vineyard growing");
    }

    #[test]
    fn the_magic_vineyard_as_a_program_draws_what_the_built_in_one_draws_zoomed_and_in_other_windows() {
        let mut s = vineyards();
        // Two chapters' stretches, the one before turned.
        s.chapter("Chapter One", 120);
        s.chapter("Chapter Two", 40);
        s.compare(3, 1.0 / 60.0);
        // Zoomed in and out, the whole vineyard nearer and further; other windows and bars.
        s.zoomed(8);
        s.windows(3);
        assert!(s.seen.iter().all(|(v, _)| v.plots.len() == 2), "both stretches drawn");
        s.said("the Vineyard zoomed");
    }

    const SNOW_FILE: &[u8] = include_bytes!("../tests/fixtures/snow.caprice-theme");

    #[test]
    fn a_theme_file_taken_is_chosen_and_played_in_its_own_colours_and_kept_as_it_came() {
        // As the gallery's "Use" will hand it one (the plan's step 6).
        let dir = std::env::temp_dir().join(format!("caprice-theme-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Harness::new();
        h.app.themes = theme::Themes::kept_in(Some(dir.join("theme.json")));
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.take_theme_file(&ctx, SNOW_FILE.to_vec(), "Magic Snow".into());
        h.frames_until("the theme", |a| a.themes.theme == theme::Theme::Own);
        let report = h.app.workshop.report.as_ref().expect("a report");
        assert!(report.added && report.problems.is_empty() && report.name == "Magic Snow", "named as its manifest says");
        assert!(report.found.iter().any(|f| f.contains("A program")) && report.found.iter().any(|f| f.contains("Its source")), "{:?}", report.found);
        assert!(report.found.iter().any(|f| f == "A picture for the gallery."), "{:?}", report.found);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Theme added").is_some(), "a window says so");
        h.click_widget("OK");
        h.frames_until("the program's first frame", |a| a.eggs.program.seen.as_ref().is_some_and(|s| s.frames > 0));
        h.wait(1.0);
        // Its own colours around the page: the built-in Snow's, as its file carries them.
        assert_eq!(theme::pal(), theme::Theme::Snow.palette());
        let seen = program_seen(&h);
        assert!(seen.stopped.is_none() && seen.desk > 100 && seen.window == 140, "the hillside and the snow: {seen:?}");
        // Kept as it came, to go to the gallery the same.
        let id = h.app.themes.own_id.clone().unwrap();
        let entry = h.app.themes.own.get(&id).unwrap();
        assert!(entry.program && entry.author == "Caprice" && entry.toolchain == "rustc 1.99.1", "{entry:?}");
        assert!(h.app.themes.own.source(&id).is_some_and(|s| s.contains("The Magic Snow, as a theme program")), "its source kept");
        assert!(bundle::write(&h.app.themes.own.bundle(&id).unwrap()).unwrap() == SNOW_FILE, "the same file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_is_never_imported_from_a_file_nor_exported_to_one() {
        // A theme file or a program's source picked anyway (the dialog offers drawings only) is
        // not added, and the window says where programs come from.
        let dir = std::env::temp_dir().join(format!("caprice-no-program-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        for (name, bytes) in [("Magic_Snow.caprice-theme", SNOW_FILE), ("snow.svg", SNOW_FILE), ("theme.rs", include_bytes!("../themes/snow/theme.rs"))] {
            std::fs::write(dir.join(name), bytes).unwrap();
            h.app.import_theme(&ctx, &dir.join(name));
            h.frames(2, vec![], Modifiers::NONE);
            let report = h.app.workshop.report.as_ref().expect("a report");
            assert!(!report.added && report.problems == [own::NO_PROGRAM_FILES], "{name}: {:?}", report.problems);
            assert!(h.painted_at("Theme not added").is_some() && h.app.workshop.building.is_none(), "{name}: nothing built");
            h.click_widget("OK");
        }
        assert!(h.app.themes.own.entries.is_empty() && h.app.themes.theme == theme::Theme::Midnight, "nothing on the shelf");

        // One on the shelf has no Export in its menu, and is never written to a file.
        in_program_theme(&mut h, FIREFLIES, 0.0);
        let id = h.app.themes.own_id.clone().unwrap();
        h.click_widget("Page");
        h.click_widget(&format!("{} ⏵", ui::theme_button(&h.app.themes.name())));
        h.click_widget("Yours");
        h.click_widget(&format!("More for {}", h.app.themes.name()));
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Delete…").is_some() && h.painted_at("Export…").is_none(), "only Delete");
        let out = dir.join("given.caprice-theme");
        h.app.export_theme_to(&id, &out);
        assert!(!out.exists(), "nothing written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_theme_file_whose_program_cannot_be_played_is_not_added_and_a_window_says_why() {
        let asks = wat::parse_str(r#"(module (import "env" "fetch" (func)) (memory (export "memory") 1 512))"#).unwrap();
        let manifest = bundle::Manifest { world: bundle::WORLD.into(), name: "Greedy".into(), ..Default::default() };
        let file = bundle::write(&bundle::Bundle { manifest, module: asks, ..Default::default() }).unwrap();
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.take_theme_file(&ctx, file, "Greedy".into());
        h.frames_until("a report", |a| a.workshop.report.is_some());
        let report = h.app.workshop.report.as_ref().unwrap();
        assert!(!report.added && report.problems.iter().any(|p| p.contains("Its program cannot be played") && p.contains("env")), "{:?}", report.problems);
        assert!(h.app.themes.own.entries.is_empty() && h.app.themes.theme == theme::Theme::Midnight, "nothing on the shelf, the theme as it was");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Theme not added").is_some());
    }

    #[test]
    fn a_program_theme_kept_with_no_picture_is_given_one_made_from_its_program() {
        // The fireflies as a theme file of a manifest and a module alone.
        let manifest = bundle::Manifest { world: bundle::WORLD.into(), name: "Fireflies".into(), ..Default::default() };
        let file = bundle::write(&bundle::Bundle { manifest, module: FIREFLIES.to_vec(), ..Default::default() }).unwrap();
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.take_theme_file(&ctx, file, "Fireflies".into());
        h.frames_until("the theme", |a| a.themes.theme == theme::Theme::Own);
        let report = h.app.workshop.report.as_ref().unwrap();
        assert!(report.notes.iter().any(|n| n.contains("Caprice makes it one from its program")), "{:?}", report.notes);
        let id = h.app.themes.own_id.clone().unwrap();
        h.frames_until("its picture", |a| a.themes.own.thumb(&id).is_some());
        let picture = h.app.themes.own.thumb(&id).unwrap();
        assert_eq!(picture.size, [320, 200], "as wide as the gallery keeps them");
        // The night sky the fireflies fly in, and the page in the middle.
        let at = |x: usize, y: usize| picture.pixels[y * 320 + x];
        assert!(at(10, 60).b() > at(10, 60).r() && at(10, 60).r() < 40, "{:?}", at(10, 60));
        assert!(at(160, 100).r() > 240, "the page: {:?}", at(160, 100));
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.workshop.thumbs.contains_key(&id), "the gallery shows it");
    }

    /// A theme program's source built and kept, as one Claude wrote is, named `name`.
    fn import_source(h: &mut Harness, name: &str, source: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("caprice-theme-source-{}-{}", std::process::id(), name.len()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        h.app.themes = theme::Themes::kept_in(Some(dir.join("theme.json")));
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.build_theme_source(&ctx, source.to_owned(), name.to_owned());
        dir
    }

    #[test]
    fn a_theme_s_source_is_built_kept_with_its_source_and_toolchain_and_played() {
        // The Snow's source alone: built (by the tests' stand-in, to the module the toolchain
        // builds from it), on the shelf, chosen and playing; with no palette of its own.
        let source = include_str!("../themes/snow/theme.rs");
        let mut h = Harness::new();
        let dir = import_source(&mut h, "Night snow", source);
        h.frames_until("the theme", |a| a.themes.theme == theme::Theme::Own);
        let report = h.app.workshop.report.as_ref().expect("a report");
        assert!(report.added && report.name == "Night snow", "named as it was asked: {:?}", report.problems);
        assert!(report.found.iter().any(|f| f.starts_with("Built in this browser")), "{:?}", report.found);
        assert!(report.notes.iter().any(|n| n.contains("no palette of its own")), "{:?}", report.notes);
        assert!(h.app.workshop.building.is_none(), "the compiler is ended once it has built it");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Theme added").is_some());
        h.click_widget("OK");
        h.frames_until("the program's first frame", |a| a.eggs.program.seen.as_ref().is_some_and(|s| s.frames > 0));
        assert!(program_seen(&h).stopped.is_none() && program_seen(&h).window == 140, "the Snow falling: {:?}", program_seen(&h));
        let id = h.app.themes.own_id.clone().unwrap();
        let entry = h.app.themes.own.get(&id).unwrap();
        assert!(entry.program && entry.toolchain == "the tests' stand-in", "kept with the toolchain that built it: {entry:?}");
        assert_eq!(h.app.themes.own.source(&id).as_deref(), Some(source), "its source kept, to be built again");
        // As it would go to the gallery: a theme file of its module and its source.
        let given = h.app.themes.own.bundle(&id).unwrap();
        assert!(given.module == include_bytes!("../tests/fixtures/snow.wasm") && given.source.as_deref() == Some(source));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_theme_s_source_with_mistakes_is_not_added_and_the_window_shows_what_the_compiler_said() {
        use platform::compiler::{Built, stand_in};
        let source = "fn frame( {";
        let said = "error: this file contains an unclosed delimiter\n --> /theme/theme.rs:1:11";
        stand_in(source, Ok(Built::Errors(said.into())));
        let mut h = Harness::new();
        let dir = import_source(&mut h, "Broken", source);
        h.frames_until("a report", |a| a.workshop.report.is_some());
        let report = h.app.workshop.report.as_ref().unwrap();
        assert!(!report.added && report.problems.iter().any(|p| p.contains("did not build")), "{:?}", report.problems);
        assert!(h.app.themes.own.entries.is_empty() && h.app.themes.theme == theme::Theme::Midnight, "nothing on the shelf");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Theme not added").is_some());
        let shown = h.painted.iter().any(|cs| matches!(&cs.shape, egui::Shape::Text(t) if t.galley.job.text.contains("unclosed delimiter")));
        assert!(shown, "the compiler's words, in the window");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_theme_being_built_says_how_far_the_compiler_has_loaded_and_can_be_stopped() {
        use platform::compiler::{State, stand_in};
        let source = "// a theme the compiler is still loading for";
        stand_in(source, Err(State::Loading { fetched: 12 << 20, of: 52 << 20 }));
        let mut h = Harness::new();
        let dir = import_source(&mut h, "Slow", source);
        h.frames_until("the build", |a| a.workshop.building.is_some());
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Building a theme").is_some(), "a window while it is built");
        assert!(h.painted_at("Loading the compiler: 12 of 52 MB").is_some() && h.painted_at("Only this once: then this browser keeps it.").is_some());
        h.click_widget("Stop");
        assert!(h.app.workshop.building.is_none() && h.app.workshop.report.is_none() && h.app.themes.own.entries.is_empty(), "stopped, nothing kept");
        assert!(h.app.shown_status.contains("not built"), "{}", h.app.shown_status);
        // A browser that cannot build says so, and nothing is kept.
        let other = "// a theme in a browser that cannot build";
        stand_in(other, Err(State::Failed { why: "Making a theme needs Chrome or Edge on a computer.".into(), unsupported: true }));
        let ctx = h.ctx.clone();
        h.app.build_theme_source(&ctx, other.to_owned(), "Other".into());
        h.frames_until("a report", |a| a.workshop.report.is_some());
        assert_eq!(h.app.workshop.report.as_ref().unwrap().problems, ["Making a theme needs Chrome or Edge on a computer."]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Claude's answer to a round of a theme being made, as the server gives it: the theme's id
    /// there, a source and its palette.
    fn written(source: &str, name: &str) -> platform::Answer {
        let colours = serde_json::json!({ "desk_top": "#101830", "desk": "#202848", "accent": "#f0b25a", "light": "no" });
        let body = serde_json::json!({ "theme": "0123456789abcdef", "source": source, "name": name, "about": "jars of light", "colours": colours, "left": { "errors": 3, "frames": 2, "change": 3 } });
        platform::Answer { status: 200, headers: Vec::new(), body: body.to_string().into_bytes() }
    }

    /// Signed in, with Claude answering the rounds with `answers`, the window opened from the
    /// gallery's Yours and `request` asked for.
    fn make_with_claude(h: &mut Harness, name: &str, answers: Vec<platform::Answer>, request: &str) -> std::rc::Rc<cloud::stand_in::StandIn> {
        ask_for_theme(h, name, answers, request, false)
    }

    /// As `make_with_claude`, with Claude still writing each round asked (`writing`) until the test
    /// says it has written.
    fn ask_for_theme(h: &mut Harness, name: &str, answers: Vec<platform::Answer>, request: &str, writing: bool) -> std::rc::Rc<cloud::stand_in::StandIn> {
        let dir = with_shelf(h, &format!("making-{name}"));
        let server = online(h, &dir, true);
        server.0.borrow_mut().theme_answers = answers.into();
        server.0.borrow_mut().writing = writing;
        h.frames(12, vec![], Modifiers::NONE);
        assert!(h.app.cloud.who.is_some(), "signed in");
        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.click_widget("Yours");
        h.click_widget("Have one made\u{2026}");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.labels().contains(making::GOES_OUT), "the writer is told where their words go");
        assert!(h.labels().contains(making::FREE), "and that it is free, for now");
        h.click_widget("A lighthouse on a cliff by the sea, a window lit for each page, a boat for each chapter");
        h.type_text(request);
        h.click_widget("Make it");
        server
    }

    /// Frames until the window shows a version to keep, or says nothing came of it.
    fn until_made(h: &mut Harness) {
        h.frames_until("the theme made", |a| !a.making.busy());
        h.frames(2, vec![], Modifiers::NONE);
    }

    /// The Gallery window, opened from the themes' menu, its first listing and pictures in.
    fn open_gallery(h: &mut Harness) {
        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.click_widget("Gallery\u{2026}");
        h.frames_until("the gallery listed", |a| !a.gallery.busy());
        h.frames(3, vec![], Modifiers::NONE);
    }

    /// The owner's look at the theme waiting, to its end.
    fn look_at_it(h: &mut Harness) {
        h.click_widget("Look at it");
        h.frames_until("the theme looked at", |a| !a.gallery.busy());
        h.frames(2, vec![], Modifiers::NONE);
    }

    #[test]
    fn a_theme_made_with_claude_is_sent_built_again_by_the_owner_published_and_used_from_the_gallery() {
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "gallery", vec![written(FIREFLIES_SOURCE, "Fireflies at dusk"), written(FIREFLIES_SOURCE, "Fireflies at dusk")], "Fireflies in jars");
        until_made(&mut h);
        h.click_widget("Keep it");
        h.frames_until("the theme", |a| a.themes.theme == theme::Theme::Own);
        let made = h.app.themes.own_id.clone().unwrap();
        // The writer is the site's owner too, as `/api/me` says it (the next test sees it said).
        server.0.borrow_mut().owner = true;
        h.app.cloud.who.as_mut().unwrap().owner = true;

        // Sent from its menu, under the name and words the writer gives it.
        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.click_widget("Yours");
        h.click_widget(&format!("More for {}", h.app.themes.name()));
        h.click_widget("Send to the gallery\u{2026}");
        assert!(h.labels().contains(gallery::WHAT_HAPPENS), "the writer is told what happens to it");
        h.click_widget("Send it");
        {
            let o = server.0.borrow();
            let [sent] = o.gallery.as_slice() else { panic!("one theme sent") };
            assert!(sent.state == "waiting" && sent.user == "ada", "queued");
            assert_eq!((sent.manifest.name.as_str(), sent.manifest.author.as_str()), ("Fireflies at dusk", "Ada"), "named as the window said");
            assert_eq!(sent.manifest.toolchain, "the tests' stand-in");
            assert!(sent.module == include_bytes!("../tests/fixtures/fireflies.wasm") && sent.source == gallery::sha256(FIREFLIES_SOURCE.as_bytes()));
        }
        assert!(h.labels().contains("Sent. It waits to be looked at"), "{}", h.labels());
        h.click_widget("Done");
        assert_eq!(h.app.themes.own.get(&made).unwrap().sent.as_deref(), Some("0000000000000001"), "the shelf knows it was sent");
        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.click_widget(&format!("More for {}", h.app.themes.name()));
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Sent to the gallery").is_some() && h.painted_at("Send to the gallery\u{2026}").is_none(), "sent once");
        h.key(Key::Escape, Modifiers::NONE);
        h.key(Key::Escape, Modifiers::NONE);

        // The owner looks at it: built again the very same, played, its pictures shown.
        open_gallery(&mut h);
        assert!(h.labels().contains("Nothing in the gallery yet"), "nothing published yet");
        h.click_widget("Waiting (1)");
        look_at_it(&mut h);
        let labels = h.labels();
        assert!(labels.contains("the very program sent, byte for byte") && labels.contains("It plays its story."), "{labels}");
        assert!(!labels.contains("more than the"), "within the points a frame is asked to keep within: {labels}");
        h.click_widget("Publish it");
        h.frames_until("published", |a| a.gallery.review_is_none());
        h.frames(2, vec![], Modifiers::NONE);
        let labels = h.labels();
        assert!(labels.contains("is published: it is in the gallery now") && !labels.contains("refused"), "a yes is told as a yes: {labels}");
        let signed = {
            let o = server.0.borrow();
            let t = &o.gallery[0];
            assert_eq!(t.state, "public");
            own::Signed { name: t.manifest.name.clone(), source: t.source.clone(), toolchain: t.manifest.toolchain.clone(), signature: t.signature.clone() }
        };
        assert!(signed.by(&cloud::stand_in::gallery_key(), include_bytes!("../tests/fixtures/fireflies.wasm")), "signed over what was built");

        // In the gallery, with its picture. A signature by any other key is not taken.
        h.click_widget("New");
        h.frames_until("its picture", |a| !a.gallery.busy() && a.gallery.pictured() == 1);
        assert!(h.labels().contains("by Ada"), "{}", h.labels());
        h.click_widget("Use");
        h.frames_until("refused", |a| !a.gallery.busy());
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.labels().contains("is not as the gallery signed it"), "{}", h.labels());
        assert_eq!(h.app.themes.own.entries.len(), 1, "nothing taken");

        // With the gallery's key, it goes on the shelf as the gallery's, and is played.
        h.app.themes.own.gallery_key = cloud::stand_in::gallery_key();
        h.click_widget("Use");
        h.frames_until("taken", |a| !a.gallery.busy() && a.themes.own.entries.iter().any(|e| e.from_gallery));
        // The writer's own theme is that very program: it becomes the gallery's, and is not there twice.
        assert_eq!(h.app.themes.own.entries.len(), 1, "not beside itself");
        assert_eq!(h.app.themes.own_id.as_deref(), Some(made.as_str()), "the theme taken is the one in use");
        let entry = h.app.themes.own.get(&made).unwrap();
        assert!(entry.from_gallery && entry.shown_name() == "Fireflies at dusk" && entry.gallery.as_ref() == Some(&signed), "{entry:?}");
        assert!(entry.sent.is_some() && h.app.themes.own.source(&made).is_some(), "still sent, with its source");
        h.frames_until("the program's first frame", |a| a.eggs.program.seen.as_ref().is_some_and(|s| s.frames > 0));
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("On your shelf").is_some(), "the gallery says it is taken");
        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.click_widget("Yours");
        assert!(h.painted_at("From Gallery").is_some() && h.painted_at("Made for you").is_none(), "shown once, as the gallery's");
    }

    #[test]
    fn a_shelf_holding_a_theme_as_made_and_as_taken_from_the_gallery_keeps_the_gallery_s_alone() {
        let dir = std::env::temp_dir().join(format!("caprice-gallery-double-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]));
        let mut signed = own::Signed { name: "Fireflies of the gallery".into(), source: "ab".repeat(32), toolchain: "1.99.1-6c798e2613f0".into(), signature: String::new() };
        signed.signature = {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(*key.sk.sign(signed.message(FIREFLIES), None))
        };
        // As an earlier Caprice left it: the theme made and sent, and the same taken, side by side.
        let mut shelf = own::Shelf::kept_in(Some(dir.clone()));
        shelf.gallery_key = *key.pk;
        let made = shelf.add_program("Mine", "", Default::default(), FIREFLIES, None).unwrap();
        shelf.set_sent(&made, "0000000000000009");
        let other = shelf.add_program("Snow", "", Default::default(), &bundle::open(SNOW_FILE, "snow").unwrap().bundle.module, None).unwrap();
        let taken = shelf.add_program("Mine", "", Default::default(), FIREFLIES, Some(signed.clone())).unwrap();
        shelf.join_doubles();
        let ids: Vec<_> = shelf.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, [other.as_str(), taken.as_str()], "the gallery's stays, and any other program");
        let entry = shelf.get(&taken).unwrap();
        assert!(entry.from_gallery && entry.sent.as_deref() == Some("0000000000000009"), "{entry:?}");
        assert!(!dir.join(format!("{made}.wasm")).exists(), "its files go with it");

        // Taken now, the writer's own becomes the gallery's; a program that is another is left alone.
        shelf.remove(&taken);
        let made = shelf.add_program("Mine", "", Default::default(), FIREFLIES, None).unwrap();
        assert_eq!(shelf.sign(&signed, FIREFLIES), Some(made.clone()));
        assert!(shelf.get(&made).unwrap().from_gallery && !shelf.get(&other).unwrap().from_gallery && shelf.entries.len() == 2);
        assert_eq!(shelf.sign(&signed, FIREFLIES), None, "the gallery's own is not signed again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_themes_menu_is_as_wide_as_its_row_of_tiles_whichever_themes_it_shows() {
        let mut h = Harness::new();
        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        let wide = |h: &mut Harness, tab: &str| {
            h.click_widget(tab);
            h.frames(3, vec![], Modifiers::NONE);
            let at = h.painted_at(tab).unwrap_or_else(|| panic!("no {tab:?}"));
            let menu = h.ctx.memory(|m| m.layer_id_at(at).and_then(|l| m.area_rect(l.id))).expect("the menu");
            menu.width()
        };
        // Yours first, whose words about making a theme are long.
        let (yours, magic, classic) = (wide(&mut h, "Yours"), wide(&mut h, "Magic"), wide(&mut h, "Classic"));
        assert!(magic < 370.0, "three tiles and the frame, no wider: {magic}");
        assert!(yours == magic && magic == classic, "{yours} {magic} {classic}");
    }

    #[test]
    fn a_theme_with_a_long_name_leaves_the_themes_menu_its_room_beside_the_page_menu() {
        let mut h = Harness::new();
        h.width = 1280.0;
        let dir = ten_of_each(&mut h, "yours-long", "Made 9");
        h.key(Key::Escape, Modifiers::NONE);
        h.app.themes.own.entries.iter_mut().find(|e| e.name == "Made 9").unwrap().name = "Grandmother's very long garden wall".into();
        h.frames(10, vec![], Modifiers::NONE);
        h.click_widget("Page");
        let button = h.widget_rect(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name()))).expect("the theme's button");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.frames(10, vec![], Modifiers::NONE);
        let menu = menu_at(&h, "Have one made\u{2026}");
        assert!(menu.left() >= button.right() && menu.right() <= h.width, "beside it: {menu:?}, the button {button:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ten themes of one's own of each kind on the shelf, the last put there the newest, and the
    /// themes' menu open at Yours. `chosen` is in use.
    fn ten_of_each(h: &mut Harness, name: &str, chosen: &str) -> std::path::PathBuf {
        let dir = with_shelf(h, name);
        let picture = own::Entry { id: String::new(), name: String::new(), about: String::new(), author: String::new(), colours: Default::default(),
            grows: false, carries: false, added: 0, program: false, toolchain: String::new(), gallery: None, from_gallery: false, sent: None };
        for (kind, program, from_gallery) in [("Taken", true, true), ("Made", true, false), ("Drawn", false, false)] {
            for k in 1..=10 {
                let name = format!("{kind} {k}");
                h.app.themes.own.entries.push(own::Entry { id: name.to_lowercase(), name, program, from_gallery, ..picture.clone() });
            }
        }
        h.frames(3, vec![], Modifiers::NONE);
        h.app.themes.theme = theme::Theme::Own;
        h.app.themes.own_id = Some(chosen.to_lowercase());
        if h.widget_rect("Page").is_none() {
            h.click_widget("More tools");
        }
        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.frames(10, vec![], Modifiers::NONE);
        dir
    }

    /// The menu on screen at `words`, which are painted in it.
    fn menu_at(h: &Harness, words: &str) -> egui::Rect {
        let at = h.painted_at(words).unwrap_or_else(|| panic!("no {words:?}"));
        h.ctx.memory(|m| m.layer_id_at(at).and_then(|l| m.area_rect(l.id))).expect("the menu")
    }

    /// Where `words` are painted, if they are there whole and not scrolled out of what they are in:
    /// the last painted, in the menu and not on the button under it that says the theme in use.
    fn in_sight(h: &Harness, words: &str) -> Option<egui::Pos2> {
        let shape = h.painted.iter().rev().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == words => Some((cs.clip_rect, t)),
            _ => None,
        });
        shape.filter(|(clip, t)| clip.expand(1.0).contains_rect(t.visual_bounding_rect())).map(|(_, t)| t.pos)
    }

    #[test]
    fn many_themes_of_one_s_own_show_the_newest_of_each_kind_together_and_the_rest_when_asked() {
        let mut h = Harness::new();
        h.height = 860.0;
        let dir = ten_of_each(&mut h, "yours-many", "Made 9");
        let menu = menu_at(&h, "Have one made\u{2026}");
        assert!(menu.top() >= 0.0 && menu.bottom() <= h.height && menu.right() <= h.width, "on the screen: {menu:?}");
        for words in ["From Gallery", "Made for you", "From SVG", "Taken 10", "Taken 5", "Made 10", "Made 5", "Drawn 10", "Drawn 5"] {
            assert!(in_sight(&h, words).is_some(), "{words} in sight with all the others");
        }
        assert!(h.painted_at("Taken 4").is_none() && h.painted_at("Drawn 4").is_none(), "two rows of each");
        // In even columns, whatever is in them.
        let x = |h: &Harness, s: &str| h.painted_at(s).unwrap_or_else(|| panic!("no {s:?}")).x;
        assert!(x(&h, "Taken 10") == x(&h, "Made 7") && x(&h, "Taken 9") == x(&h, "Drawn 6") && x(&h, "Made 8") == x(&h, "Drawn 5"), "three columns");

        h.click_widget("Show all 10, Made for you");
        h.frames(10, vec![], Modifiers::NONE);
        assert!(in_sight(&h, "Made 1").is_some() && h.painted_at("Taken 4").is_none(), "all of those, two rows of the others");
        let grown = menu_at(&h, "Have one made\u{2026}");
        assert!(grown.bottom() <= h.height, "it scrolls, rather than grow past the screen: {grown:?}");
        h.click_widget("Show fewer, Made for you");
        h.frames(10, vec![], Modifiers::NONE);
        assert!(h.painted_at("Made 1").is_none() && in_sight(&h, "Drawn 5").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_theme_in_use_is_in_sight_when_the_menu_opens_however_old_it_is() {
        let mut h = Harness::new();
        h.height = 600.0;
        let dir = ten_of_each(&mut h, "yours-oldest", "Drawn 1");
        let over = in_sight(&h, "Drawn 1").expect("its kind shown whole, and scrolled to");
        assert!(over.x > menu_at(&h, "Have one made\u{2026}").left(), "in the menu: {over:?}");
        // Scrolled away from, it is left alone: only opening goes there.
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 2000.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move };
        h.frames(1, vec![egui::Event::PointerMoved(over)], Modifiers::NONE);
        h.frames(1, vec![wheel], Modifiers::NONE);
        h.frames(40, vec![], Modifiers::NONE);
        assert!(in_sight(&h, "From Gallery").is_some() && in_sight(&h, "Drawn 2").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_theme_s_menu_opens_when_clicked_and_not_when_the_pointer_passes_it() {
        let mut h = Harness::new();
        let dir = ten_of_each(&mut h, "yours-more", "Made 9");
        let more = h.widget_rect("More for Drawn 8").expect("its menu's button").center();
        h.frames(20, vec![egui::Event::PointerMoved(more)], Modifiers::NONE);
        assert!(h.painted_at("Export\u{2026}").is_none(), "passed over");
        h.click_widget("More for Drawn 8");
        h.frames(10, vec![], Modifiers::NONE);
        assert!(h.painted_at("Export\u{2026}").is_some() && h.painted_at("Send to the gallery\u{2026}").is_none(), "a drawing's");
        h.click_widget("Delete\u{2026}");
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.painted_at("Delete theme?").is_some() && h.labels().contains("Drawn 8"), "{}", h.labels());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_a_phone_the_themes_menu_fits_the_screen_its_tiles_two_to_a_row_where_three_have_no_room() {
        for (width, height) in [(340.0, 700.0), (390.0, 844.0), (844.0, 390.0)] {
            let mut h = Harness::new();
            (h.width, h.height) = (width, height);
            let dir = ten_of_each(&mut h, "yours-phone", "Made 9");
            let menu = menu_at(&h, "Have one made\u{2026}");
            assert!(menu.left() >= 0.0 && menu.right() <= width && menu.top() >= 0.0 && menu.bottom() <= height, "{width} x {height}: {menu:?}");
            // Two to a row on the narrowest, three where there is room.
            let first = h.painted_at("Made 10").expect("the newest");
            let here = in_sight(&h, "Made 9").expect("the theme in use");
            let next = h.painted_at("Made 8").expect("the next");
            assert!(here.y == first.y && (next.y == first.y) == (width > 340.0), "{width} x {height}: {first:?} {here:?} {next:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The Gallery window open on a phone's screen, three themes in it by `author`.
    fn gallery_on_a_phone(h: &mut Harness, name: &str, author: &str) -> (std::path::PathBuf, std::rc::Rc<cloud::stand_in::StandIn>) {
        h.width = 340.0;
        let dir = with_shelf(h, name);
        let server = online(h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        let public = |id: &str| {
            let mut b = bundle::open(SNOW_FILE, "snow").unwrap().bundle;
            b.manifest.author = author.into();
            cloud::stand_in::Sent { id: id.into(), user: "bea".into(), file: bundle::write(&b).unwrap(), manifest: b.manifest, module: b.module,
                source: String::new(), state: "public".into(), why: String::new(), signature: String::new() }
        };
        server.0.borrow_mut().gallery = vec![public("00000000000000a1"), public("00000000000000a2"), public("00000000000000a3")];
        let ctx = h.ctx.clone();
        h.app.open_gallery(&ctx);
        h.frames_until("the gallery listed", |a| !a.gallery.busy());
        h.frames(4, vec![], Modifiers::NONE);
        (dir, server)
    }

    #[test]
    fn the_owner_takes_a_theme_down_from_the_gallery_once_asked_and_its_writer_is_told() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "gallery-take-down");
        let server = online(&mut h, &dir, true);
        server.0.borrow_mut().owner = true;
        let public = |id: &str, name: &str| {
            let mut b = bundle::open(SNOW_FILE, "snow").unwrap().bundle;
            b.manifest.name = name.into();
            cloud::stand_in::Sent { id: id.into(), user: "ada".into(), file: bundle::write(&b).unwrap(), manifest: b.manifest, module: b.module,
                source: String::new(), state: "public".into(), why: String::new(), signature: String::new() }
        };
        server.0.borrow_mut().gallery = vec![public("00000000000000a1", "The Magic Castle"), public("00000000000000a2", "Magic Lighthouse")];
        h.frames(12, vec![], Modifiers::NONE);
        assert!(h.app.cloud.who.as_ref().is_some_and(|w| w.owner), "the owner, as /api/me says");
        open_gallery(&mut h);
        assert!(h.labels().contains("The Magic Castle") && h.labels().contains("Magic Lighthouse"), "{}", h.labels());

        // Asked once more, and thought better of: nothing goes.
        h.click_under("Take down\u{2026}", "The Magic Castle");
        assert!(h.labels().contains("Out of the gallery for everyone?"), "{}", h.labels());
        h.click_widget("Keep it");
        assert!(!h.labels().contains("Out of the gallery for everyone?"));
        assert!(server.0.borrow().gallery.iter().all(|t| t.state == "public"), "nothing taken down");

        // Asked again, and taken down: the gallery shows it no more, and its writer reads why.
        h.click_under("Take down\u{2026}", "The Magic Castle");
        h.click_widget("Take it down");
        h.frames_until("taken down", |a| !a.gallery.busy());
        h.frames(2, vec![], Modifiers::NONE);
        let states: Vec<String> = server.0.borrow().gallery.iter().map(|t| t.state.clone()).collect();
        assert_eq!(states, ["removed", "public"], "the castle's, whose button was clicked: {states:?}");
        let labels = h.labels();
        assert!(labels.contains("\u{201c}The Magic Castle\u{201d} is taken out of the gallery. Writers who took it keep it."), "{labels}");
        assert!(h.painted_at("Magic Lighthouse").is_some(), "{labels}");
        assert_eq!(h.labels().matches("Use").count(), 1, "one theme left: {labels}");
        h.click_widget("Sent by you");
        h.frames_until("listed", |a| !a.gallery.busy());
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.labels().contains("Taken out of the gallery"), "its writer told: {}", h.labels());

        // A writer who is not the owner is offered nothing of the kind.
        let mut h = Harness::new();
        let dir_b = with_shelf(&mut h, "gallery-take-down-writer");
        let server_b = online(&mut h, &dir_b, true);
        server_b.0.borrow_mut().gallery = vec![public("00000000000000a1", "The Magic Castle")];
        h.frames(12, vec![], Modifiers::NONE);
        open_gallery(&mut h);
        assert!(h.labels().contains("The Magic Castle") && h.painted_at("Take down\u{2026}").is_none(), "{}", h.labels());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn the_gallery_window_fits_a_phone_s_screen_and_goes_when_the_story_is_closed() {
        let mut h = Harness::new();
        let (dir, _server) = gallery_on_a_phone(&mut h, "gallery-phone", "Bea");
        let ctx = h.ctx.clone();
        let window = h.ctx.memory(|m| m.area_rect(egui::Id::new("theme_gallery_window"))).unwrap();
        assert!(h.ctx.content_rect().contains_rect(window), "all of it on the screen: {window:?}");
        let uses: Vec<_> = h.painted.iter().filter_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "Use" => Some(t.pos),
            _ => None,
        }).collect();
        assert!(uses.len() == 3 && uses.iter().all(|p| window.contains(*p)), "each theme's button in it: {uses:?}");

        // Back at the welcome page, and in the next story, it is gone.
        h.app.leave(&ctx, fileio::Leaving::Home);
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.app.start.open && !h.app.gallery.open, "closed with the story");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_gallery_theme_shows_its_words_on_its_card_and_the_buttons_of_a_row_stand_in_line() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "gallery-cards");
        let server = online(&mut h, &dir, true);
        let words = ["", "Hush, falling flakes, and a warm light",
            "Snow falls on a frozen lake by the igloos, the lanterns glow, and far away the starlings turn over the hills at dusk"];
        let public = |k: usize| {
            let mut b = bundle::open(SNOW_FILE, "snow").unwrap().bundle;
            b.manifest.name = format!("Snow {k}");
            b.manifest.about = words[k].into();
            cloud::stand_in::Sent { id: format!("00000000000000a{k}"), user: "bea".into(), file: bundle::write(&b).unwrap(), manifest: b.manifest,
                module: b.module, source: String::new(), state: "public".into(), why: String::new(), signature: String::new() }
        };
        server.0.borrow_mut().gallery = (0..3).map(public).collect();
        h.frames(12, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.open_gallery(&ctx);
        h.frames_until("the gallery listed", |a| !a.gallery.busy());
        h.frames(4, vec![], Modifiers::NONE);

        // The words are on the card, not only under the pointer; long ones cut short in two lines.
        let shown: Vec<_> = h.painted.iter().filter_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if words[1..].contains(&t.galley.job.text.as_str()) => Some((t.galley.job.text.clone(), t.galley.rows.len(), t.galley.elided)),
            _ => None,
        }).collect();
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(shown.iter().all(|(_, rows, _)| *rows <= 2) && shown.iter().any(|(w, _, cut)| w == words[2] && *cut), "{shown:?}");
        // Three cards in a row, and their buttons in line whatever their words.
        let uses: Vec<_> = h.painted.iter().filter_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "Use" => Some(t.pos),
            _ => None,
        }).collect();
        assert_eq!(uses.len(), 3, "{uses:?}");
        assert!(uses.iter().all(|p| (p.y - uses[0].y).abs() < 0.5) && uses[0].x < uses[1].x - 100.0, "{uses:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_name_under_a_gallery_theme_is_cut_short_before_its_button() {
        let mut h = Harness::new();
        let (dir, _server) = gallery_on_a_phone(&mut h, "gallery-long-name", "Anselm Benedikt Schaefer of the Lighthouse");
        let painted = |h: &Harness, which: &dyn Fn(&str) -> bool| -> Vec<egui::Rect> {
            h.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if which(&t.galley.job.text) => Some(t.galley.rect.translate(t.pos.to_vec2())),
                _ => None,
            }).collect()
        };
        let names = painted(&h, &|t| t.starts_with("by "));
        let buttons = painted(&h, &|t| t == "Use");
        let window = h.ctx.memory(|m| m.area_rect(egui::Id::new("theme_gallery_window"))).unwrap();
        assert!(names.len() == 3 && buttons.len() == 3, "each theme says who made it, and offers itself: {names:?}");
        assert!(names.iter().all(|n| n.width() > 20.0 && window.contains_rect(*n)), "some of the name, in the window: {names:?}");
        assert!(names.iter().all(|n| buttons.iter().all(|b| !n.intersects(*b))), "no name runs under a button: {names:?}, {buttons:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finger_tapping_beside_the_gallery_s_cross_closes_it() {
        let mut h = Harness::new();
        platform::set_pressed_by_finger(true);
        let (dir, _server) = gallery_on_a_phone(&mut h, "gallery-finger", "Bea");
        tap_beside_the_cross(&mut h);
        assert!(!h.app.gallery.open, "closed by the tap");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A finger's tap where it lands meaning the cross of the one window open: a little to its
    /// left, in the title bar, off the cross itself.
    fn tap_beside_the_cross(h: &mut Harness) {
        let cross = h.widget_rect("Close window").expect("the window's cross");
        let at = cross.center() - egui::vec2(cross.width() / 2.0 + 10.0, -3.0);
        assert!(!cross.contains(at));
        finger_down(h, at);
        finger_up(h, at);
        h.frames(2, vec![], Modifiers::NONE);
    }

    #[test]
    fn a_finger_tapping_beside_a_window_s_cross_closes_it_whether_the_window_moves_or_not() {
        let mut h = Harness::new();
        platform::set_pressed_by_finger(true);
        // One that moves and is resized, and one that moves; the gallery does neither.
        h.click_widget("Scratchpad");
        assert!(h.app.scratchpad_open);
        // Dragged from there, it is moved, not closed. Dragged by the pointer: the tests' finger
        // moves no window, from anywhere on its title bar.
        let window = || egui::Id::new("scratchpad");
        let before = h.ctx.memory(|m| m.area_rect(window())).unwrap();
        let cross = h.widget_rect("Close window").unwrap();
        let from = cross.center() - egui::vec2(cross.width() / 2.0 + 10.0, -3.0);
        h.press_at(from, true);
        for k in 1..=6 {
            h.frames(1, vec![egui::Event::PointerMoved(from - egui::vec2(10.0 * k as f32, 0.0))], Modifiers::NONE);
        }
        h.press_at(from - egui::vec2(60.0, 0.0), false);
        h.frames(2, vec![], Modifiers::NONE);
        let after = h.ctx.memory(|m| m.area_rect(window())).unwrap();
        assert!(h.app.scratchpad_open && after.left() < before.left() - 40.0, "moved: {before:?} to {after:?}");
        tap_beside_the_cross(&mut h);
        assert!(!h.app.scratchpad_open, "the scratchpad closed by the tap");
        h.click_widget("File");
        h.click_widget("Versions\u{2026} ");
        assert!(h.app.keep.open);
        tap_beside_the_cross(&mut h);
        assert!(!h.app.keep.open, "the versions closed by the tap");
    }

    #[test]
    fn yours_shows_the_themes_from_the_gallery_those_made_with_claude_and_the_drawings_apart_and_sends_each_once() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "yours-grouped");
        let server = online(&mut h, &dir, true);
        server.0.borrow_mut().owner = true;
        h.frames(12, vec![], Modifiers::NONE);
        h.app.themes.own.gallery_key = cloud::stand_in::gallery_key();
        // Snow made with Claude and sent; fireflies taken from the gallery; and a drawing.
        let file = |toolchain: &str| {
            let mut b = bundle::open(SNOW_FILE, "snow").unwrap().bundle;
            b.manifest.toolchain = toolchain.into();
            b.module = include_bytes!("../tests/fixtures/fireflies.wasm").to_vec();
            b.source = Some(FIREFLIES_SOURCE.into());
            b.manifest.name = "Fireflies".into();
            b
        };
        let snow = bundle::open(SNOW_FILE, "snow").unwrap().bundle;
        let made = h.app.themes.own.add_bundle(&snow, None).unwrap();
        h.app.themes.own.set_sent(&made, "0000000000000009");
        let module = include_bytes!("../tests/fixtures/fireflies.wasm");
        let signed = {
            use base64::Engine;
            let mut s = own::Signed { name: "Fireflies in the gallery".into(), source: gallery::sha256(FIREFLIES_SOURCE.as_bytes()), toolchain: "the tests' stand-in".into(), signature: String::new() };
            let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]));
            s.signature = base64::engine::general_purpose::STANDARD.encode(*key.sk.sign(s.message(module), None));
            s
        };
        h.app.themes.own.add_bundle(&file("the tests' stand-in"), Some(signed)).unwrap();
        h.app.themes.own.check_signatures();
        in_own_theme(&mut h, own::TEMPLATE, 0.0);
        assert_eq!(h.app.themes.own.entries.len(), 3);

        h.click_widget("Page");
        h.click_widget(&format!("{} \u{23f5}", ui::theme_button(&h.app.themes.name())));
        h.click_widget("Yours");
        assert_eq!(h.missing_glyphs(), Vec::<String>::new(), "every letter is in its font");
        let at = |h: &Harness, s: &str| h.painted_at(s).unwrap_or_else(|| panic!("no {s:?}")).y;
        let (gallery, claude, svg) = (at(&h, "From Gallery"), at(&h, "Made for you"), at(&h, "From SVG"));
        assert!(gallery < claude && claude < svg, "in that order");
        let gallery_name = at(&h, "Fireflies in the gallery");
        assert!(gallery < gallery_name && gallery_name < claude, "shown under the gallery's name, among the gallery's");
        // The one sent says so; none of them offers to be sent again.
        h.click_widget("More for Fireflies in the gallery");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Send to the gallery\u{2026}").is_none(), "the gallery's own is not sent back");
    }

    #[test]
    fn the_owner_refuses_a_theme_that_is_not_built_again_the_same_and_says_why() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "gallery-refused");
        let server = online(&mut h, &dir, true);
        server.0.borrow_mut().owner = true;
        h.frames(12, vec![], Modifiers::NONE);
        assert!(h.app.cloud.who.as_ref().is_some_and(|w| w.owner), "the owner, as /api/me says");
        // Two sent from elsewhere: one built by another toolchain, one whose module is not its source's.
        let sent = |id: &str, toolchain: &str, source: &str| {
            let mut b = bundle::open(SNOW_FILE, "snow").unwrap().bundle;
            b.manifest.toolchain = toolchain.into();
            b.source = Some(source.into());
            let file = bundle::write(&b).unwrap();
            cloud::stand_in::Sent { id: id.into(), user: "bea".into(), file, manifest: b.manifest, module: b.module, source: gallery::sha256(source.as_bytes()),
                state: "waiting".into(), why: String::new(), signature: String::new() }
        };
        let snow = include_str!("../themes/snow/theme.rs");
        server.0.borrow_mut().gallery = vec![sent("00000000000000a1", "rustc 1.99.1", snow)];
        open_gallery(&mut h);
        h.click_widget("Waiting (1)");
        look_at_it(&mut h);
        assert!(h.labels().contains("It was built by the toolchain rustc 1.99.1"), "{}", h.labels());
        h.click_widget("Publish it");
        h.frames(4, vec![], Modifiers::NONE);
        assert_eq!(server.0.borrow().gallery[0].state, "waiting", "not published");
        // The next comes meanwhile, and is shown once this one is decided.
        server.0.borrow_mut().gallery.push(sent("00000000000000a2", "the tests' stand-in", FIREFLIES_SOURCE));
        h.click_widget("Why it is not taken");
        h.type_text("Built by an older Caprice");
        h.click_widget("Refuse it");
        h.frames_until("refused", |a| a.gallery.review_is_none());
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.labels().contains("is refused: its writer reads why"), "{}", h.labels());
        {
            let o = server.0.borrow();
            assert_eq!((o.gallery[0].state.as_str(), o.gallery[0].why.as_str()), ("refused", "Built by an older Caprice"));
        }
        h.frames(4, vec![], Modifiers::NONE);
        assert!(h.labels().contains("Waiting (1)"), "the refused one waits no more");
        look_at_it(&mut h);
        assert!(h.labels().contains("Built again from its source, it is not the program sent"), "{}", h.labels());
        h.click_widget("Publish it");
        h.frames(4, vec![], Modifiers::NONE);
        assert_eq!(server.0.borrow().gallery[1].state, "waiting", "not published");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_owner_is_shown_the_themes_waiting_and_the_gallery_is_for_writers_signed_in() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "gallery-not-owner");
        let server = online(&mut h, &dir, false);
        h.frames(12, vec![], Modifiers::NONE);
        open_gallery(&mut h);
        assert!(h.labels().contains("The gallery is for writers signed in"), "{}", h.labels());
        assert!(!server.0.borrow().asked.iter().any(|a| a.contains("/api/gallery")), "nothing asked of the gallery");

        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "gallery-not-owner-signed-in");
        let server_b = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        open_gallery(&mut h);
        let labels = h.labels();
        assert!(labels.contains("Sent by you") && !labels.contains("Waiting"), "{labels}");
        assert!(!server_b.0.borrow().asked.iter().any(|a| a.contains("/waiting")), "not even asked");
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const FIREFLIES_SOURCE: &str = include_str!("../themes/fireflies/theme.rs");

    #[test]
    fn a_theme_made_with_claude_is_built_shown_to_claude_once_changed_and_kept_when_the_writer_says() {
        let mut h = Harness::new();
        let answers = vec![written(FIREFLIES_SOURCE, "Fireflies at dusk"), written(FIREFLIES_SOURCE, "Fireflies at dusk"), written(include_str!("../themes/snow/theme.rs"), "Snow at dusk")];
        let server = make_with_claude(&mut h, "kept", answers, "Fireflies in jars");
        until_made(&mut h);
        {
            let o = server.0.borrow();
            let kinds: Vec<Option<&str>> = o.theme_rounds.iter().map(|r| r.1.as_deref()).collect();
            assert_eq!(kinds, [None, Some("frames")], "begun, then shown its pictures once");
            assert_eq!((o.theme_rounds[0].0.as_str(), o.theme_rounds[0].2.as_slice()), ("/api/theme-program", &b"Fireflies in jars"[..]));
            let (path, _, body, headers) = &o.theme_rounds[1];
            let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()).unwrap_or_default();
            assert_eq!(path, "/api/theme-program/0123456789abcdef", "the same theme");
            let moments = header("X-Caprice-Moments");
            assert!(moments.starts_with("begun,written,finishing") && body[0] as usize == moments.split(',').count(), "{moments}");
            assert!(body.windows(8).any(|w| w == [137, 80, 78, 71, 13, 10, 26, 10]), "PNGs");
            let points: Vec<usize> = header("X-Caprice-Points").split(',').map(|p| p.parse().unwrap()).collect();
            assert!(points.len() == 2 && points[0] > 0 && points[1] > 0, "{points:?}");
        }
        assert!(h.painted_at("Fireflies at dusk").is_some() && h.painted_at("Keep it").is_some(), "shown to the writer");
        // Six pictures, the carrier's and the one without the page among them: the five small ones
        // in a row as wide as the large one, the window no wider for them.
        let window = h.ctx.memory(|m| m.area_rect(egui::Id::new("theme_making"))).expect("the window");
        assert!(window.width() <= 520.0, "{}", window.width());
        assert!(h.app.themes.own.entries.is_empty(), "nothing kept before the writer says");
        assert!(h.painted_at(making::FREE).is_some(), "free, said beside Keep it too");
        assert!(server.0.borrow().themes_kept.is_empty());

        // A change: asked, built, shown, not shown to Claude again.
        h.click_widget("Or say what to change");
        h.type_text("Make it snow");
        h.click_widget("Change it");
        until_made(&mut h);
        let kinds: Vec<Option<String>> = server.0.borrow().theme_rounds.iter().map(|r| r.1.clone()).collect();
        assert_eq!(kinds.last().unwrap().as_deref(), Some("change"));
        assert_eq!(kinds.len(), 3);
        assert_eq!(server.0.borrow().theme_rounds[2].2, b"Make it snow");
        assert!(h.painted_at("Snow at dusk").is_some());

        h.click_widget("Keep it");
        h.frames_until("the theme", |a| a.themes.theme == theme::Theme::Own);
        let id = h.app.themes.own_id.clone().unwrap();
        let entry = h.app.themes.own.get(&id).unwrap().clone();
        assert!(entry.program && entry.name == "Snow at dusk" && entry.toolchain == "the tests' stand-in", "{entry:?}");
        assert_eq!(entry.colours.get("accent").map(String::as_str), Some("#f0b25a"), "its palette kept");
        assert!(h.app.themes.own.source(&id).is_some_and(|s| s.contains("The Magic Snow, as a theme program")));
        assert!(h.app.themes.own.thumb(&id).is_some(), "its picture, from its preview");
        assert!(!h.app.making.open && !h.app.making.busy(), "the window closes");
        assert_eq!(server.0.borrow().themes_kept, ["0123456789abcdef"], "the server is told it was kept, once");
        h.frames_until("the program's first frame", |a| a.eggs.program.seen.as_ref().is_some_and(|s| s.frames > 0));
        assert!(program_seen(&h).stopped.is_none());
    }

    #[test]
    fn a_theme_is_begun_as_soon_as_the_writer_asks_with_no_choice_of_room() {
        // Every theme is given the same room for now: no weighing, no simple or rich (2026-11-20).
        let mut h = Harness::new();
        let fireflies = || written(FIREFLIES_SOURCE, "Fireflies at dusk");
        let server = ask_for_theme(&mut h, "begun", vec![fireflies()], "Treehouses", false);
        h.frames(1, vec![], Modifiers::NONE);
        assert!(h.app.making.busy(), "at work at once");
        assert!(h.painted_at("Make it rich").is_none() && h.painted_at("Make it simple").is_none(), "{}", h.painted_texts());
        until_made(&mut h);
        assert!(h.painted_at("Keep it").is_some());
        let o = server.0.borrow();
        assert!(!o.asked.iter().any(|a| a.contains("/api/theme-estimate")), "the request is not weighed: {:?}", o.asked);
        let (_, _, body, headers) = &o.theme_rounds[0];
        assert_eq!(body.as_slice(), b"Treehouses");
        assert!(!headers.iter().any(|(k, _)| k == "X-Caprice-Tier"), "never rich: {headers:?}");
    }

    #[test]
    fn a_theme_that_has_cost_enough_already_is_shown_to_the_writer_without_a_look_at_its_pictures() {
        // The server leaves no look once a theme is dear (`THEME_LOOK_MICRO`): here, a mistake put right.
        let dear = |source: &str| {
            let mut answer = written(source, "Jars");
            let mut body: serde_json::Value = serde_json::from_slice(&answer.body).unwrap();
            body["left"]["frames"] = 0.into();
            answer.body = body.to_string().into_bytes();
            answer
        };
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "dear", vec![written("// not yet a theme", "Jars"), dear(FIREFLIES_SOURCE)], "Jars of light");
        // The steps counted a look (seven of them) until the server said there is none: then they
        // promise no more than come.
        h.frames_until("the look taken off the steps", |a| a.making.step().is_some_and(|(_, of, _)| of == 4));
        until_made(&mut h);
        let kinds: Vec<Option<String>> = server.0.borrow().theme_rounds.iter().map(|r| r.1.clone()).collect();
        assert_eq!(kinds.iter().map(Option::as_deref).collect::<Vec<_>>(), [None, Some("errors")], "no look at its pictures");
        assert!(h.painted_at("Jars").is_some() && h.painted_at("Keep it").is_some(), "shown to the writer as it is");
    }

    #[test]
    fn mistakes_go_back_to_claude_unseen_and_a_theme_that_never_works_says_so_keeping_nothing() {
        // A source with mistakes (the tests' compiler builds only the themes of themes/), then one
        // that works; the look at its pictures finds Claude busy, and the version that works stays.
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "fixed", vec![written("// not yet a theme", "Jars"), written(FIREFLIES_SOURCE, "Jars")], "Jars of light");
        until_made(&mut h);
        let rounds = server.0.borrow().theme_rounds.clone();
        let kinds: Vec<Option<&str>> = rounds.iter().map(|r| r.1.as_deref()).collect();
        assert_eq!(kinds, [None, Some("errors"), Some("frames")]);
        assert!(String::from_utf8_lossy(&rounds[1].2).contains("builds only the themes of themes/"), "the compiler's words, to Claude");
        assert!(h.painted_at("Keep it").is_some(), "the version that works, after all");
        let shown = h.painted.iter().any(|cs| matches!(&cs.shape, egui::Shape::Text(t) if t.galley.job.text.contains("builds only")));
        assert!(!shown, "never the compiler's words to the writer");

        // Never built, whatever Claude does: given up after the fixes the server allows.
        let mut h = Harness::new();
        let never = (0..5).map(|_| written("// never a theme", "Never")).collect();
        let server = make_with_claude(&mut h, "never", never, "Something impossible");
        until_made(&mut h);
        assert_eq!(server.0.borrow().theme_rounds.len(), 4, "begun and three fixes");
        assert!(h.painted_at(making::NEVER_WORKED).is_some());
        assert!(h.painted_at("Start again").is_some() && h.painted_at("Keep it").is_none());
        assert!(h.app.themes.own.entries.is_empty(), "nothing kept");
    }

    /// Sources the tests' compiler builds to modules of the world's exports written by hand, each
    /// standing for a program that misbehaves: one that stops while playing, one the load check
    /// refuses, one that draws a point more than a phone's desk is asked to keep within (a mesh of
    /// no triangles, cheap to draw: the points are what is counted). Its points.
    fn misbehaving_sources() -> u32 {
        use platform::program::{Stand, stand_in};
        let world = |frame: &str, import: &str| wat::parse_str(format!(r#"(module {import} (memory (export "memory") 10 512)
            (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 600000)
            (func (export "events") (param i32 i32))
            (func (export "frame") (param i32) (result i32) {frame} i32.const 1024)
            (func (export "cabi_post_frame") (param i32)))"#)).unwrap();
        let (failing, heavy) = (world("unreachable", ""), world("nop", ""));
        let unloadable = world("nop", r#"(import "env" "now" (func))"#);
        assert!(eggs::program::check(&unloadable).is_err());
        stand_in(&failing, || Stand::Fails("unreachable"));
        let points = gallery::BUDGET.0 as u32 + 1;
        let words = [vec![1, 0, 0, 0, 0, 0, 0, 0, 4, points, 0], vec![0; 3 * points as usize]].concat();
        stand_in(&heavy, move || Stand::Words(words.clone()));
        let built = |source: &str, module: &[u8]| {
            platform::compiler::stand_in(source, Ok(platform::compiler::Built::Module { module: module.to_vec(), toolchain: "the tests' stand-in".into(), ms: 1 }))
        };
        built("// stops", &failing);
        built("// will not load", &unloadable);
        built("// heavy", &heavy);
        points
    }

    #[test]
    fn what_caprice_finds_of_a_program_that_built_goes_back_to_claude_as_checks_unseen_by_the_writer() {
        // Stopped while playing, refused by the load check, too heavy: each goes back as `checks`,
        // in Caprice's words, and the light version after them is shown to Claude and the writer.
        let points = misbehaving_sources();
        let mut h = Harness::new();
        let answers = vec![written("// stops", "Jars"), written("// will not load", "Jars"), written("// heavy", "Jars"), written(FIREFLIES_SOURCE, "Jars"), written(FIREFLIES_SOURCE, "Jars")];
        let server = make_with_claude(&mut h, "checked", answers, "Jars of light");
        until_made(&mut h);
        let rounds = server.0.borrow().theme_rounds.clone();
        let kinds: Vec<Option<&str>> = rounds.iter().map(|r| r.1.as_deref()).collect();
        assert_eq!(kinds, [None, Some("checks"), Some("checks"), Some("checks"), Some("frames")]);
        let said: Vec<String> = rounds.iter().map(|r| String::from_utf8_lossy(&r.2).into_owned()).collect();
        assert!(said[1].starts_with("Caprice stopped it while playing the story: it failed"), "{}", said[1]);
        assert!(said[2].starts_with("Caprice will not play its program:") && said[2].contains("env"), "{}", said[2]);
        assert!(said[3].contains(&format!("at most {points} points a frame on a phone's desk")) && said[3].contains("within 100000 and 320000"), "{}", said[3]);
        assert!(h.painted_at("Keep it").is_some(), "the version that passed");
        assert!(painted_texts(&h).iter().all(|t| !t.contains("points a frame") && !t.contains("Caprice stopped it")), "never the checks to the writer");
    }

    /// A theme that stretches its sky over `area`, the desk at the fitting zoom, as the gallery's
    /// Magic Castle did: zoomed out it stops short of the window's edges.
    struct SkyOverArea;

    impl theme_sdk::Theme for SkyOverArea {
        fn new() -> SkyOverArea {
            SkyOverArea
        }

        fn frame(&mut self, input: &theme_sdk::Input, out: &mut theme_sdk::Out) {
            out.desk.solid(input.area.corners(), theme_sdk::Color::rgb(60, 40, 110));
        }
    }

    #[test]
    fn a_theme_whose_sky_stops_short_of_the_window_zoomed_out_is_told_claude_with_its_pictures_unseen_by_the_writer() {
        use platform::program::{Stand, stand_in};
        let short = wat::parse_str(r#"(module (memory (export "memory") 15 512)
            (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 600000)
            (func (export "events") (param i32 i32))
            (func (export "frame") (param i32) (result i32) i32.const 1024)
            (func (export "cabi_post_frame") (param i32)))"#).unwrap();
        stand_in(&short, || Stand::Theme(Box::new(theme_sdk::Running::<SkyOverArea>::new())));
        platform::compiler::stand_in("// sky over area", Ok(platform::compiler::Built::Module { module: short, toolchain: "the tests' stand-in".into(), ms: 1 }));
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "short", vec![written("// sky over area", "Short"), written(FIREFLIES_SOURCE, "Jars")], "A sky");
        until_made(&mut h);
        let rounds = server.0.borrow().theme_rounds.clone();
        let kinds: Vec<Option<&str>> = rounds.iter().map(|r| r.1.as_deref()).collect();
        assert_eq!(kinds, [None, Some("frames")], "told with the pictures, not in a round of its own");
        let said = String::from_utf8_lossy(&rounds[1].2).into_owned();
        assert!(said.contains("stop short") && said.contains("`Input::shown`, not `Input::area`"), "{said}");
        let moments = rounds[1].3.iter().find(|(k, _)| k == "X-Caprice-Moments").map(|(_, v)| v.clone());
        assert_eq!(moments.as_deref(), Some("begun,written,finishing,zoomed out,without the page"), "Claude sees it zoomed out, and whole");
        assert!(h.painted_at("Keep it").is_some() && painted_texts(&h).iter().all(|t| !t.contains("stop short")), "never the checks to the writer");
    }

    /// A theme that lays grass along its ground from where what shows begins, as the gallery's Magic
    /// Lighthouse laid the grass on its cliff: it streams sideways as the writer zooms.
    struct GrassFromShown;

    impl theme_sdk::Theme for GrassFromShown {
        fn new() -> GrassFromShown {
            GrassFromShown
        }

        fn frame(&mut self, input: &theme_sdk::Input, out: &mut theme_sdk::Out) {
            let (s, u, foot) = (input.shown, input.unit, input.ground.y);
            let mut x = s.left();
            while x < s.right() {
                out.desk.line(theme_sdk::pt(x, foot), theme_sdk::pt(x + u, foot - 7.0 * u), 1.2 * u, theme_sdk::Color::rgb(150, 220, 110));
                x += 3.0 * u;
            }
        }
    }

    #[test]
    fn a_theme_that_slides_as_the_writer_zooms_is_told_claude_with_its_pictures_or_alone_without_them() {
        use platform::program::{Stand, stand_in};
        let sliding = wat::parse_str(r#"(module (memory (export "memory") 16 512)
            (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 600000)
            (func (export "events") (param i32 i32))
            (func (export "frame") (param i32) (result i32) i32.const 1024)
            (func (export "cabi_post_frame") (param i32)))"#).unwrap();
        stand_in(&sliding, || Stand::Theme(Box::new(theme_sdk::Running::<GrassFromShown>::new())));
        platform::compiler::stand_in("// grass from shown", Ok(platform::compiler::Built::Module { module: sliding, toolchain: "the tests' stand-in".into(), ms: 1 }));
        // Claude still to see its pictures: told with them, one round where there were two.
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "sliding", vec![written("// grass from shown", "Meadow"), written(FIREFLIES_SOURCE, "Jars")], "A meadow");
        until_made(&mut h);
        let rounds = server.0.borrow().theme_rounds.clone();
        let kinds: Vec<Option<&str>> = rounds.iter().map(|r| r.1.as_deref()).collect();
        assert_eq!(kinds, [None, Some("frames")]);
        let (body, pngs) = (&rounds[1].2, body_pictures(&rounds[1].2));
        let said = String::from_utf8_lossy(&body[pngs..]).into_owned();
        assert!(said.starts_with("It plays, but part of it slides as the writer zooms") && said.contains("never from where `shown` begins"), "{said}");
        assert!(!said.contains("stop short"), "only what is wrong: {said}");
        assert!(h.painted_at("Keep it").is_some() && painted_texts(&h).iter().all(|t| !t.contains("slides")), "never the checks to the writer");

        // No look to come (the theme dear already): told alone, as a fix.
        let mut dear = written("// grass from shown", "Meadow");
        let mut answer: serde_json::Value = serde_json::from_slice(&dear.body).unwrap();
        answer["left"]["frames"] = 0.into();
        dear.body = answer.to_string().into_bytes();
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "sliding-dear", vec![dear, written(FIREFLIES_SOURCE, "Jars")], "A meadow");
        until_made(&mut h);
        let rounds = server.0.borrow().theme_rounds.clone();
        let kinds: Vec<Option<&str>> = rounds.iter().map(|r| r.1.as_deref()).collect();
        assert_eq!(kinds, [None, Some("checks")]);
        assert!(String::from_utf8_lossy(&rounds[1].2).starts_with("It plays, but part of it slides as the writer zooms"));
        assert!(h.painted_at("Keep it").is_some());
    }

    /// Where the words after a picture round's PNGs begin: a count, the lengths, the PNGs.
    fn body_pictures(body: &[u8]) -> usize {
        let count = body[0] as usize;
        1 + 4 * count + (0..count).map(|k| u32::from_le_bytes(body[1 + 4 * k..5 + 4 * k].try_into().unwrap()) as usize).sum::<usize>()
    }

    #[test]
    fn a_theme_too_heavy_however_often_it_is_sent_back_is_still_offered_to_keep() {
        // When the fixes run out, the writer still has the near miss, rather than nothing.
        misbehaving_sources();
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "heavy", (0..5).map(|_| written("// heavy", "Heavy")).collect(), "Something heavy");
        until_made(&mut h);
        let kinds: Vec<Option<String>> = server.0.borrow().theme_rounds.iter().map(|r| r.1.clone()).collect();
        assert_eq!(kinds.iter().map(Option::as_deref).collect::<Vec<_>>(), [None, Some("checks"), Some("checks"), Some("checks"), Some("frames")]);
        assert!(h.painted_at("Keep it").is_some() && h.painted_at(making::NEVER_WORKED).is_none());
    }

    #[test]
    fn a_lighter_version_is_not_lost_to_a_heavier_one_that_cannot_be_made_lighter() {
        misbehaving_sources();
        let mut h = Harness::new();
        let answers = vec![written(FIREFLIES_SOURCE, "Jars"), written("// heavy", "Heavy"), written("// heavy", "Heavy"), written("// heavy", "Heavy"), written("// heavy", "Heavy")];
        let server = make_with_claude(&mut h, "lighter", answers, "Jars of light");
        until_made(&mut h);
        let kinds: Vec<Option<String>> = server.0.borrow().theme_rounds.iter().map(|r| r.1.clone()).collect();
        assert_eq!(kinds.iter().map(Option::as_deref).collect::<Vec<_>>(), [None, Some("frames"), Some("checks"), Some("checks"), Some("checks")]);
        assert!(h.painted_at("The newest version draws more than a writer's desk can carry. This is the version before.").is_some());
        assert!(h.painted_at("Jars").is_some() && h.painted_at("Heavy").is_none() && h.painted_at("Keep it").is_some(), "the light one");
    }

    #[test]
    fn a_theme_is_made_only_for_a_writer_signed_in_and_what_the_server_says_is_shown() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.make_theme();
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Sign in first: themes are made for writers signed in.").is_some() && h.painted_at("Make it").is_none());

        // Signed in, with Claude busy.
        let mut h = Harness::new();
        let server = make_with_claude(&mut h, "busy", Vec::new(), "A lighthouse");
        until_made(&mut h);
        assert_eq!(server.0.borrow().theme_rounds.len(), 1);
        assert!(h.painted_at("Many themes are being made just now: try again in a few minutes.").is_some(), "the server's words");
        h.click_widget("Start again");
        assert!(h.painted_at("Make it").is_some(), "back to the request");
        assert!(h.labels().contains("A lighthouse"), "as it was written");
    }

    /// A text painted last frame that names Claude, besides the menu of Claude's own features.
    fn names_claude(h: &Harness) -> Option<String> {
        painted_texts(h).into_iter().find(|t| t.contains("Claude") && t != "Claude")
    }

    #[test]
    fn a_theme_being_made_shows_its_steps_and_its_time_and_never_names_claude() {
        let mut h = Harness::new();
        let fireflies = || written(FIREFLIES_SOURCE, "Fireflies at dusk");
        let server = ask_for_theme(&mut h, "steps", vec![fireflies(), fireflies()], "Fireflies", true);
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.app.making.waiting(), Some(making::Kind::Begin));
        let told = format!("We prepare the theme (up to {} minutes) and show it once it is done. Go on writing meanwhile: closing this window does not stop it.", making::UP_TO_MINUTES);
        assert!(h.painted_at(&told).is_some(), "how long it takes");
        assert!(h.painted_at("Step 2 of 7").is_some() && h.painted_at("Writing the theme\u{2026}").is_some(), "{}", h.painted_texts());

        // Three minutes of writing, the server saying every 15 s that it is at it.
        for _ in 0..12 {
            h.time += 15.0;
            server.beat();
            h.frames(1, vec![], Modifiers::NONE);
        }
        assert!(h.painted_at("3 min 00 s").is_some(), "the time so far: {}", h.painted_texts());
        assert!(!h.painted_texts().contains("No word"), "the server is heard");
        assert_eq!(names_claude(&h), None);
        // Half a minute without word: said, and gone once the server is heard again.
        h.time += 30.0;
        h.frames(1, vec![], Modifiers::NONE);
        assert!(h.painted_at("No word from Caprice's server for 30 s: the connection may be lost.").is_some(), "{}", h.painted_texts());
        server.beat();
        h.frames(1, vec![], Modifiers::NONE);
        assert!(!h.painted_texts().contains("No word"));

        // Written: built and tried, then looked over, still at the step it reached.
        server.written();
        server.0.borrow_mut().writing = true;
        h.frames_until("the look at its pictures", |a| a.making.waiting() == Some(making::Kind::Frames));
        h.frames(1, vec![], Modifiers::NONE);
        assert!(h.painted_at("Step 5 of 7").is_some() && h.painted_at("Looking it over, to make it lovelier\u{2026}").is_some(), "{}", h.painted_texts());
        assert!(h.painted_at("So far:").is_some(), "the version that works, meanwhile");
        assert_eq!(names_claude(&h), None);
        server.written();
        until_made(&mut h);
        assert!(h.painted_at("Keep it").is_some() && h.painted_at("Fireflies at dusk").is_some());
        assert_eq!(names_claude(&h), None);
    }

    #[test]
    fn a_theme_being_made_says_plainly_when_the_network_or_the_server_is_lost() {
        // The device loses its network while the theme is written: said at once; a minute on, the
        // theme is lost with it.
        let mut h = Harness::new();
        let server = ask_for_theme(&mut h, "offline", Vec::new(), "A lighthouse", true);
        h.frames(3, vec![], Modifiers::NONE);
        server.0.borrow_mut().offline = true;
        h.frames(1, vec![], Modifiers::NONE);
        assert!(h.painted_at("Lost network. Waiting for it to come back\u{2026}").is_some(), "{}", h.painted_texts());
        assert!(h.app.making.busy(), "it may come back in time");
        h.time += 61.0;
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at(making::LOST_NETWORK).is_some() && h.painted_at("Start again").is_some(), "{}", h.painted_texts());
        assert!(!h.app.making.busy());

        // Online, but no word from the server for a minute.
        let mut h = Harness::new();
        let server = ask_for_theme(&mut h, "silent", Vec::new(), "A lighthouse", true);
        h.frames(3, vec![], Modifiers::NONE);
        h.time += 61.0;
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at(making::LOST_SERVER).is_some(), "{}", h.painted_texts());
        assert!(server.0.borrow().theme_rounds.is_empty(), "never answered");

        // The request failing outright, offline and online.
        for (offline, said) in [(true, making::LOST_NETWORK), (false, making::LOST_SERVER)] {
            let mut h = Harness::new();
            let server = ask_for_theme(&mut h, &format!("failing-{offline}"), vec![platform::Answer::default()], "A lighthouse", true);
            h.frames(2, vec![], Modifiers::NONE);
            server.0.borrow_mut().offline = offline;
            server.written();
            until_made(&mut h);
            assert!(h.painted_at(said).is_some(), "{}", h.painted_texts());
        }

        // Gone wrong after the server had begun answering with spaces: what it says is in the body.
        let mut h = Harness::new();
        let body = br#"     {"error":422,"message":"This theme cannot be made: ask for something else"}"#.to_vec();
        make_with_claude(&mut h, "refused", vec![platform::Answer { status: 200, headers: Vec::new(), body }], "Something");
        until_made(&mut h);
        assert!(h.painted_at("This theme cannot be made: ask for something else.").is_some(), "{}", h.painted_texts());
        assert_eq!(names_claude(&h), None);
    }

    #[test]
    fn a_sketch_option_is_offered_only_on_desktop_never_on_a_phone() {
        // On a desktop screen, "Draw a sketch…" is offered beside "Make it" / "Sign in…".
        let mut h = Harness::new();
        h.frames(2, vec![], Modifiers::NONE);
        h.app.make_theme();
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Draw a sketch\u{2026}").is_some(), "offered on desktop: {}", h.painted_texts());

        // Switching to the sketch view shows the four inks and the canvas.
        h.click_widget("Draw a sketch\u{2026}");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Black").is_some() && h.painted_at("Blue").is_some() && h.painted_at("Red").is_some() && h.painted_at("Green").is_some());
        assert!(h.painted_at("the pages lie here").is_some());

        // On a phone held upright (narrow), the sketch option is hidden and it falls back to words.
        h.width = 390.0;
        h.height = 844.0;
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Draw a sketch\u{2026}").is_none(), "not offered on upright phone: {}", h.painted_texts());
        assert!(h.painted_at("the pages lie here").is_none(), "sketch sheet hidden on narrow screen");

        // On a phone held sideways (wide window, short physical screen), still hidden.
        h.width = 844.0;
        h.height = 390.0;
        h.monitor = Some(egui::vec2(844.0, 390.0));
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Draw a sketch\u{2026}").is_none(), "not offered on sideways phone: {}", h.painted_texts());
        assert!(h.painted_at("the pages lie here").is_none());
    }

    #[test]
    fn a_theme_can_be_begun_from_a_hand_drawn_sketch_and_shortcuts_never_type_into_the_story() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "making-sketch");
        let server = online(&mut h, &dir, true);
        let answers = vec![written(FIREFLIES_SOURCE, "Sketched Jars"), written(FIREFLIES_SOURCE, "Sketched Jars")];
        server.0.borrow_mut().theme_answers = answers.into();
        h.frames(12, vec![], Modifiers::NONE);
        assert!(h.app.cloud.who.is_some(), "signed in");
        h.type_text("Chapter one.");
        let before_story = h.text();

        // Open "Make a theme" and switch to the sketch sheet.
        h.app.make_theme();
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Draw a sketch\u{2026}");
        h.frames(2, vec![], Modifiers::NONE);

        // Ink shortcuts (1-4, E, Ctrl+Z) switch tools and never type into or undo the story behind.
        h.key(Key::Num2, Modifiers::NONE);
        assert_eq!(h.app.making.sketch.tool, sketch::Tool::Pen(sketch::Ink::Blue));
        h.key(Key::Num3, Modifiers::NONE);
        assert_eq!(h.app.making.sketch.tool, sketch::Tool::Pen(sketch::Ink::Red));
        h.key(Key::E, Modifiers::NONE);
        assert_eq!(h.app.making.sketch.tool, sketch::Tool::Rubber);
        h.key(Key::Num1, Modifiers::NONE);
        assert_eq!(h.app.making.sketch.tool, sketch::Tool::Pen(sketch::Ink::Black));
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.text(), before_story, "sketch shortcuts never touch the story");

        // Draw two inks (including inside the page area) and add optional words, then click "Make it".
        h.app.making.sketch.add_stroke(sketch::Ink::Black, 7.0, vec![egui::pos2(200.0, 600.0), egui::pos2(240.0, 320.0)]);
        h.app.making.sketch.add_stroke(sketch::Ink::Blue, 7.0, vec![egui::pos2(640.0, 400.0), egui::pos2(680.0, 420.0)]);
        h.app.making.request = "A cliff and waves".into();
        h.frames(2, vec![], Modifiers::NONE);
        h.click_widget("Make it");
        until_made(&mut h);

        let rounds = server.0.borrow().theme_rounds.clone();
        assert_eq!(rounds.len(), 2, "sketch begin + frames look");
        assert_eq!((rounds[0].0.as_str(), rounds[0].1.as_deref()), ("/api/theme-program", Some("sketch")));
        let body = &rounds[0].2;
        assert_eq!(body[0], 3, "whole + black + blue PNGs");
        let tail_at = body_pictures(body);
        let parsed: serde_json::Value = serde_json::from_slice(&body[tail_at..]).expect("valid sketch JSON");
        assert_eq!(parsed["words"], "A cliff and waves");
        assert_eq!(parsed["strokes"].as_array().unwrap().len(), 2);
        assert_eq!(rounds[1].1.as_deref(), Some("frames"));
        assert!(h.painted_at("Sketched Jars").is_some() && h.painted_at("Keep it").is_some());
        assert_eq!(names_claude(&h), None);

        // "Start again" keeps the sketch intact so the writer can adjust and retry.
        h.click_widget("Start again");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.making.sketching && h.app.making.sketch.strokes.len() == 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_theme_zoomed_out_quickly_never_leaves_the_edges_of_the_window_bare() {
        // Its frame comes a frame late, laid out for the desk as it was then: zoomed further out
        // since, it is drawn at the zoom it was made for until the next comes, so its sky still
        // reaches the window's edges. Zoomed in, it covers more than the window and follows at once.
        let mut h = Harness::new();
        in_program_theme(&mut h, FIREFLIES, 0.0);
        h.wait(1.0);
        let press = |key| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        let mut seen = vec![program_seen(&h)];
        for _ in 0..5 {
            h.frames(1, vec![press(Key::Minus)], Modifiers::COMMAND);
            seen.push(program_seen(&h));
        }
        assert!(seen.last().unwrap().view < seen[0].view - 0.2, "zoomed out: {} → {}", seen[0].view, seen.last().unwrap().view);
        for w in seen.windows(2) {
            assert!(w[1].zoom >= w[1].view - 1e-4, "never drawn further out than its frame reaches: {} {}", w[1].zoom, w[1].view);
            assert!((w[1].zoom - w[0].view).abs() < 1e-4, "at the zoom its frame was asked at: {} {}", w[1].zoom, w[0].view);
        }
        h.wait(1.0);
        let settled = program_seen(&h);
        assert!((settled.zoom - settled.view).abs() < 1e-4, "then where the view is: {settled:?}");
        for _ in 0..5 {
            h.frames(1, vec![press(Key::Equals)], Modifiers::COMMAND);
            let s = program_seen(&h);
            assert!((s.zoom - s.view).abs() < 1e-4, "zoomed in, at once: {s:?}");
        }
    }

    /// A theme laid out as the guide says: a castle beside the page, a little in from the right of
    /// the desk, and a hill on its ground under the page's middle.
    struct Castle;

    impl theme_sdk::Theme for Castle {
        fn new() -> Castle {
            Castle
        }

        fn frame(&mut self, input: &theme_sdk::Input, out: &mut theme_sdk::Out) {
            let (u, ground) = (input.unit, input.ground);
            out.ground = 20.0;
            out.desk.circle(theme_sdk::pt(input.area.right() - 150.0 * u, ground.y - 80.0 * u), 30.0 * u, theme_sdk::Color::rgb(200, 0, 1));
            out.desk.circle(theme_sdk::pt(ground.x - 300.0 * u, ground.y), 40.0 * u, theme_sdk::Color::rgb(1, 0, 200));
        }
    }

    #[test]
    fn a_program_theme_zoomed_in_about_the_pointer_stays_under_the_page_between_its_frames() {
        use platform::program::{Stand, stand_in};
        // Zooming about the pointer beside the page moves the page's middle, and the theme's ground
        // under it, a long way each frame. A frame laid out about where the ground was is drawn
        // about it, put where the ground is now: drawn about the ground of the moment, the hill was
        // 870 points off the page's middle at four times the zoom, and the world shook as frames came.
        let castle = wat::parse_str(r#"(module (memory (export "memory") 12 512)
            (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 600000)
            (func (export "events") (param i32 i32))
            (func (export "frame") (param i32) (result i32) i32.const 1024)
            (func (export "cabi_post_frame") (param i32)))"#).unwrap();
        stand_in(&castle, || Stand::Theme(Box::new(theme_sdk::Running::<Castle>::new())));
        let mut h = Harness::new();
        in_program_theme(&mut h, &castle, 0.0);
        h.app.eggs.painted = Some(Vec::new());
        h.wait(1.0);
        let hill = |h: &Harness| h.app.eggs.painted.clone().unwrap_or_default().iter().find_map(|s| match s {
            egui::Shape::Circle(k) if k.fill == egui::Color32::from_rgb(1, 0, 200) => Some(k.center),
            _ => None,
        }).expect("drawn");
        let page = h.app.last_page_rect;
        let beside = hill(&h).x - page.center().x;
        let over = egui::pos2(page.right() + 150.0, page.center().y);
        for _ in 0..12 {
            h.frames(1, vec![egui::Event::PointerMoved(over), egui::Event::Zoom(1.15)], Modifiers::NONE);
            let (zoom, middle) = (program_seen(&h).zoom, h.app.last_page_rect.center().x);
            let off = hill(&h).x - (middle + beside * zoom);
            assert!(off.abs() < 0.5, "the hill as far from the page's middle as zoomed: {off} points off at {zoom}");
        }
        assert!(program_seen(&h).zoom > 3.9, "zoomed in as far as it goes");
    }

    #[test]
    fn a_program_theme_zoomed_about_the_pointer_beside_the_page_keeps_its_world_in_proportion() {
        use platform::program::{Stand, stand_in};
        // The desk it lays out on is the desk at the fitting zoom, whatever the zoom and wherever
        // the page has moved: given the desk that shows instead, the castle stayed by the window's
        // edge as it grew, and slid about the hill behind it.
        let castle = wat::parse_str(r#"(module (memory (export "memory") 11 512)
            (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 600000)
            (func (export "events") (param i32 i32))
            (func (export "frame") (param i32) (result i32) i32.const 1024)
            (func (export "cabi_post_frame") (param i32)))"#).unwrap();
        stand_in(&castle, || Stand::Theme(Box::new(theme_sdk::Running::<Castle>::new())));
        let mut h = Harness::new();
        in_program_theme(&mut h, &castle, 0.0);
        h.app.eggs.painted = Some(Vec::new());
        h.wait(1.0);
        let circles = |h: &Harness| {
            let shapes = h.app.eggs.painted.clone().unwrap_or_default();
            let at = |c: egui::Color32| shapes.iter().find_map(|s| match s {
                egui::Shape::Circle(k) if k.fill == c => Some((k.center, k.radius)),
                _ => None,
            }).expect("drawn");
            (at(egui::Color32::from_rgb(200, 0, 1)), at(egui::Color32::from_rgb(1, 0, 200)))
        };
        let ((castle_at, castle_r), (hill_at, _)) = circles(&h);
        let apart = castle_at - hill_at;
        let mut zoomed = 1.0;
        for k in 0..12 {
            // Ctrl+scroll over the castle, then out again over the left of the desk.
            let (over, by) = if k < 8 { (castle_at, 1.15) } else { (hill_at - egui::vec2(200.0, 0.0), 1.0 / 1.15) };
            h.frames(1, vec![egui::Event::PointerMoved(over), egui::Event::Zoom(by)], Modifiers::NONE);
            for _ in 0..3 {
                let seen = program_seen(&h);
                let ((c, r), (hill, _)) = circles(&h);
                assert!(((c - hill) - apart * seen.zoom).length() < 0.5, "the castle as far from the hill as zoomed: {:?} {:?} at {}", c - hill, apart * seen.zoom, seen.zoom);
                assert!((r - castle_r * seen.zoom).abs() < 0.1, "as large as zoomed");
                zoomed = f32::max(zoomed, seen.zoom);
                h.frames(1, vec![], Modifiers::NONE);
            }
        }
        assert!(zoomed > 1.8, "zoomed in far: {zoomed}");
    }

    #[test]
    fn a_program_theme_that_fails_or_draws_more_than_it_may_is_stopped_with_a_word_why() {
        use platform::program::{Stand, stand_in};
        // Modules of the world's exports, written by hand, each standing for a program that
        // misbehaves (no WebAssembly is run under the tests).
        let world = |frame: &str| wat::parse_str(format!(r#"(module (memory (export "memory") 10 512)
            (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 600000)
            (func (export "events") (param i32 i32))
            (func (export "frame") (param i32) (result i32) {frame} i32.const 1024)
            (func (export "cabi_post_frame") (param i32)))"#)).unwrap();
        let (failing, over) = (world("unreachable"), world("nop"));
        stand_in(&failing, || Stand::Fails("unreachable"));
        let mut h = Harness::new();
        in_program_theme(&mut h, &failing, 0.0);
        assert!(program_seen(&h).stopped.is_some_and(|w| w.starts_with("it failed")), "{:?}", program_seen(&h));
        assert!(h.app.shown_status.contains("the theme was stopped"), "{}", h.app.shown_status);
        assert!(h.app.eggs.program.drawn().desk.is_empty(), "the usual desk");

        // One polygon of a point more than a frame may have, all its points at 0, 0.
        let points = eggs::program::MOST_POINTS as u32 + 1;
        let words = [vec![1, 0, 0, 0, 0, 0, 0, 0, 2, 0xff00_00ff, points], vec![0; 2 * points as usize]].concat();
        stand_in(&over, move || Stand::Words(words.clone()));
        let mut h = Harness::new();
        in_program_theme(&mut h, &over, 0.0);
        h.frames(10, vec![], Modifiers::NONE);
        let seen = program_seen(&h);
        assert!(seen.stopped.as_ref().is_some_and(|w| w.contains(&format!("more than the {} a theme may", eggs::program::MOST_POINTS))), "{seen:?}");
    }

    #[test]
    fn a_gallery_theme_is_shown_under_the_gallery_s_name_until_a_byte_of_it_changes() {
        let dir = std::env::temp_dir().join(format!("caprice-gallery-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]));
        let mut signed = own::Signed { name: "Fireflies of the gallery".into(), source: "ab".repeat(32), toolchain: "1.99.1-6c798e2613f0".into(), signature: String::new() };
        signed.signature = {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(*key.sk.sign(signed.message(FIREFLIES), None))
        };
        let mut shelf = own::Shelf::kept_in(Some(dir.clone()));
        shelf.gallery_key = *key.pk;
        let id = shelf.add_program("Mine", "", Default::default(), FIREFLIES, Some(signed.clone())).unwrap();
        assert!(shelf.get(&id).unwrap().from_gallery);
        assert_eq!(shelf.get(&id).unwrap().shown_name(), "Fireflies of the gallery");

        // Read again from its folder, with Caprice's own key: none of it is the gallery's.
        let shelf = own::Shelf::kept_in(Some(dir.clone()));
        assert!(!shelf.get(&id).unwrap().from_gallery, "signed by another key than Caprice's");

        // With a byte of its module changed (in its producers' note, so it still runs), it is the
        // writer's own, under its own name.
        let file = dir.join(format!("{id}.wasm"));
        let mut module = std::fs::read(&file).unwrap();
        let at = module.windows(5).position(|w| w == b"rustc").expect("the producers' note");
        module[at] = b'R';
        assert_eq!(eggs::program::check(&module), Ok(()));
        std::fs::write(&file, &module).unwrap();
        let mut shelf = own::Shelf::kept_in(Some(dir.clone()));
        shelf.gallery_key = *key.pk;
        shelf.check_signatures();
        let entry = shelf.get(&id).unwrap();
        assert!(!entry.from_gallery && entry.shown_name() == "Mine");
        // And the module as it was is the gallery's again.
        std::fs::write(&file, FIREFLIES).unwrap();
        shelf.check_signatures();
        assert!(shelf.get(&id).unwrap().from_gallery);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_theme_gallery_shows_one_s_own_themes_to_choose_export_and_delete() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("Page");
        h.click_widget("Midnight Ink ⏵");
        h.click_widget("Yours");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Get the template…").is_some() && h.painted_at("Import a theme…").is_some(), "with none yet, how to begin");
        h.key(Key::Escape, Modifiers::NONE);
        in_own_theme(&mut h, own::TEMPLATE, 0.0);
        let id = h.app.themes.own_id.clone().unwrap();
        let ctx = h.ctx.clone();
        h.app.themes.choose(&ctx, theme::Theme::Lagoon);
        h.wait(1.0);
        h.click_widget("Page");
        h.click_widget("Lagoon ⏵");
        h.click_widget("Yours");
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.app.workshop.thumbs.contains_key(&id), "its little picture");
        h.click_widget("Moonlit Bay");
        h.wait(1.0);
        assert_eq!((h.app.themes.theme, h.app.themes.own_id.as_deref()), (theme::Theme::Own, Some(id.as_str())));

        // Exported, it can be imported again as it was.
        let path = std::env::temp_dir().join(format!("caprice-own-export-{}.svg", std::process::id()));
        h.app.export_theme_to(&id, &path);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("id=\"desk\"") && written.contains("Moonlit Bay"));
        let _ = std::fs::remove_file(&path);

        h.app.theme_asked(&ctx, own::Ask::Delete(id.clone()));
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.painted_at("Delete theme?").is_some(), "asked first");
        h.click_widget("Delete");
        assert!(h.app.themes.own.entries.is_empty());
        assert_eq!(h.app.themes.theme, theme::Theme::Midnight, "the usual theme in its place");
    }

    fn painted_contrast(h: &Harness, words: &str) -> f32 {
        let at = h.painted.iter().position(|cs| matches!(&cs.shape, egui::Shape::Text(t) if t.galley.job.text == words)).expect(words);
        let egui::Shape::Text(t) = &h.painted[at].shape else { unreachable!() };
        let section = t.galley.job.sections[0].format.color;
        let ink = if section == egui::Color32::PLACEHOLDER { t.fallback_color } else { section };
        let mid = t.visual_bounding_rect().center();
        // The last fill drawn under it before it (a frame's fill comes with its shadow, in a list).
        fn fill_at(shape: &egui::Shape, at: egui::Pos2) -> Option<egui::Color32> {
            match shape {
                egui::Shape::Rect(r) if r.rect.contains(at) && r.fill.a() == 255 => Some(r.fill),
                egui::Shape::Vec(shapes) => shapes.iter().rev().find_map(|s| fill_at(s, at)),
                _ => None,
            }
        }
        let under = h.painted[..at].iter().rev().find_map(|cs| fill_at(&cs.shape, mid));
        let lum = |c: egui::Color32| {
            let f = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        };
        let (a, b) = (lum(ink), lum(under.expect("something under the words")));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_look_a_text_box_has_reads_clearly_in_its_menu() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let b = h.new_text_box("Shaded", "A box");
        h.right_click_at(h.on_page(b.pos + egui::vec2(20.0, 12.0)));
        h.frames(30, vec![], Modifiers::NONE); // done fading in
        let (chosen, other) = (painted_contrast(&h, "Shaded"), painted_contrast(&h, "Simple"));
        assert!(chosen >= 4.5 && other >= 4.5, "the look in use {chosen:.1}, another {other:.1}");
    }

    /// Writes a sample PDF for checking by eye:
    /// `CAPRICE_SAMPLE_PDF=/some/file.pdf cargo test sample_pdf`, then `pdftoppm -png` it.
    #[test]
    fn sample_pdf() {
        let Some(out) = std::env::var_os("CAPRICE_SAMPLE_PDF") else { return };
        // Laid out once opened, by an App that has loaded its fonts.
        let doc = export::sample::sample_doc();
        let mut h = Harness::new();
        h.app.doc = doc;
        let mut h = h.reopened("sample-pdf");
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, 0, false);
        h.app.insert_image_bytes(&ctx, images::test_png(200, 100, [9, 99, 199])).unwrap();
        let typing = h.app.typing.clone();
        h.app.doc.full_paginate(&ctx, &typing);
        let pdf = h.app.pdf(&ctx, 0..=h.app.last()).unwrap();
        std::fs::write(out, pdf).unwrap();
    }

    /// The Magic Garden chosen and washed in, the balloon coming every time (`odds`) or never.
    fn in_the_garden(h: &mut Harness, odds: f64) {
        in_the_theme(h, theme::Theme::Garden, odds);
    }

    /// `theme` chosen and washed in, what brings a chapter title coming every time (`odds`) or never.
    fn in_the_theme(h: &mut Harness, theme: theme::Theme, odds: f64) {
        h.frames(3, vec![], Modifiers::NONE);
        let ctx = h.ctx.clone();
        h.app.themes.choose(&ctx, theme);
        h.app.eggs.odds = Some(odds);
        h.wait(1.0);
    }

    /// "Chapter One" made a chapter title with the Chapter button, the caret after it.
    fn chapter_one(h: &mut Harness) {
        h.type_text("Chapter One");
        h.pick_style("Chapter");
    }

    fn beside_the_page(h: &Harness, plant: egui::Rect) -> bool {
        let page = h.app.last_page_rect;
        plant.right() < page.left() || plant.left() > page.right()
    }

    #[test]
    fn in_the_magic_garden_a_plant_grows_beside_the_pages_as_the_story_grows() {
        let mut h = Harness::new();
        in_the_garden(&mut h, 0.0);
        let first = h.app.eggs.plants.clone();
        assert_eq!(first.len(), 1, "one plant for a story without chapters");
        assert!(beside_the_page(&h, first[0].0), "on the desk, not on the page: {:?}", first[0].0);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(220));
        let growing = h.app.eggs.plants[0].0;
        h.frames(200, vec![], Modifiers::NONE);
        let grown = h.app.eggs.plants[0].0;
        assert!(growing.height() < grown.height(), "it grows in sight: {} then {}", growing.height(), grown.height());
        assert!(grown.height() > first[0].0.height() * 2.0 && grown.bottom() == first[0].0.bottom(), "taller, from the same root");
        assert!(beside_the_page(&h, grown));

        // Taking the pages away again stops it growing; it does not wilt.
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.eggs.plants[0].0.height(), grown.height());
    }

    #[test]
    fn each_chapter_grows_its_own_plant_and_flowers_once_the_next_begins() {
        let mut h = Harness::new();
        in_the_garden(&mut h, 0.0);
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(160));
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(h.app.eggs.plants.iter().map(|p| p.1).collect::<Vec<_>>(), [false], "a bud while the chapter is being written");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("The next morning.");
        h.frames(200, vec![], Modifiers::NONE);
        let plants = h.app.eggs.plants.clone();
        assert_eq!(plants.iter().map(|p| p.1).collect::<Vec<_>>(), [true, false], "the first chapter flowered");
        assert!(plants[0].0.height() > plants[1].0.height(), "the longer chapter is the taller plant");
        let page = h.app.last_page_rect;
        assert!(plants[0].0.right() < page.left() && plants[1].0.left() > page.right(), "one on either side of the page");
        assert!(h.app.eggs.lift.is_none(), "the balloon was kept away");
    }

    #[test]
    fn the_garden_grows_only_in_its_theme_the_houses_only_in_the_city_and_nothing_brings_a_title_elsewhere() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::City, 1.0);
        assert!(h.app.eggs.plants.is_empty(), "no garden in the city");
        let mut h = Harness::new();
        in_the_garden(&mut h, 0.0);
        assert!(h.app.eggs.houses.is_empty() && h.app.eggs.ships.is_empty(), "no houses or ships in the garden");
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Sea, 1.0);
        chapter_one(&mut h);
        assert!(h.app.eggs.plants.is_empty() && h.app.eggs.houses.is_empty() && !h.app.eggs.ships.is_empty());
        assert!(h.app.eggs.lift.is_none(), "no one brings a title to the sea");
        assert!(h.app.eggs.forest.is_none(), "no forest at sea");
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Forest, 1.0);
        chapter_one(&mut h);
        assert!(h.app.eggs.forest.is_some());
        assert!(h.app.eggs.plants.is_empty() && h.app.eggs.houses.is_empty() && h.app.eggs.ships.is_empty());
        assert!(h.app.eggs.reef.is_none(), "no reef in the forest");
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Reef, 1.0);
        chapter_one(&mut h);
        assert!(h.app.eggs.reef.is_some() && h.app.eggs.forest.is_none() && h.app.eggs.ships.is_empty());
        assert!(h.app.eggs.lift.is_some_and(|l| matches!(l.by, eggs::Carrier::Octopus { .. })), "the octopus brings it");
        assert!(h.app.eggs.snow.is_none(), "no snow under the sea");
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Snow, 1.0);
        chapter_one(&mut h);
        assert!(h.app.eggs.snow.is_some() && h.app.eggs.reef.is_none() && h.app.eggs.plants.is_empty());
        assert!(h.app.eggs.lift.is_none(), "nothing brings a title to the snow");
        assert!(h.app.eggs.vineyard.is_none(), "no vines in the snow");
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Vineyard, 1.0);
        chapter_one(&mut h);
        assert!(h.app.eggs.vineyard.is_some() && h.app.eggs.snow.is_none() && h.app.eggs.plants.is_empty() && h.app.eggs.lift.is_none(), "the vineyard alone, nothing bringing the title");
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.eggs.odds = Some(1.0);
        chapter_one(&mut h);
        assert!(h.app.eggs.plants.is_empty() && h.app.eggs.houses.is_empty() && h.app.eggs.ships.is_empty() && h.app.eggs.lift.is_none());
        assert!(h.app.eggs.forest.is_none() && h.app.eggs.reef.is_none() && h.app.eggs.snow.is_none() && h.app.eggs.vineyard.is_none());
    }

    #[test]
    fn a_long_story_s_city_fills_the_desk_on_both_sides_and_grows_higher() {
        let mut h = Harness::new();
        // A story that has had two hundred pages.
        h.app.doc.garden = vec![200];
        in_the_theme(&mut h, theme::Theme::City, 0.0);
        let houses = h.app.eggs.houses.clone();
        let page = h.app.last_page_rect;
        assert!(houses.iter().any(|h| h.0.right() < page.left()) && houses.iter().any(|h| h.0.left() > page.right()), "on both sides: {houses:?}");
        assert!(houses.iter().all(|house| beside_the_page(&h, house.0) && house.0.right() <= 1240.0 && house.0.left() >= 0.0));
        assert_eq!(houses.iter().map(|h| h.1).sum::<usize>(), 200);
        assert!(houses.iter().all(|h| h.1 > 7), "each higher than a house gets while there is room: {houses:?}");
    }

    #[test]
    fn in_the_magic_city_each_new_page_gives_a_house_a_floor_made_of_light_from_a_window() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::City, 0.0);
        let first = h.app.eggs.houses.clone();
        assert_eq!(first.iter().map(|h| h.1).collect::<Vec<_>>(), [1], "a house of one floor for a story of one page");
        assert!(beside_the_page(&h, first[0].0), "on the desk, not on the page: {:?}", first[0].0);
        while h.app.doc.pages() < 2 {
            h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(5));
        }
        let light = h.app.eggs.light.expect("a light comes to make the new floor");
        assert!(first[0].0.expand(20.0).contains(light.center()) && light.width() < 20.0, "out of the house's window: {light:?}");
        assert_eq!(h.app.eggs.houses[0].1, 1, "not a floor yet");
        h.frames(150, vec![], Modifiers::NONE);
        assert!(h.app.eggs.light.is_none(), "the light became the floor");
        let two = h.app.eggs.houses[0];
        assert!(two.1 == 2 && two.0.height() > first[0].0.height() * 1.9 && two.0.bottom() == first[0].0.bottom(), "{two:?}");

        // A floor for every page, built one after the other; taking the pages away leaves them.
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(220));
        let pages = h.app.doc.pages();
        h.frames(30, vec![], Modifiers::NONE);
        let floors = |h: &Harness| h.app.eggs.houses.iter().map(|h| h.1).sum::<usize>();
        assert!(floors(&h) < pages, "built in sight");
        h.frames(600, vec![], Modifiers::NONE);
        assert_eq!(floors(&h), pages);
        assert!(h.app.eggs.houses.iter().all(|house| beside_the_page(&h, house.0)));
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(floors(&h), pages);
    }

    #[test]
    fn a_window_made_narrower_and_wider_again_moves_no_floor_from_one_house_to_another() {
        let mut h = Harness::new();
        // A story that has had a hundred and twenty pages.
        h.app.doc.garden = vec![120];
        in_the_theme(&mut h, theme::Theme::City, 0.0);
        let floors = |h: &Harness| h.app.eggs.houses.iter().map(|h| h.1).collect::<Vec<_>>();
        let was = floors(&h);
        assert_eq!(was.iter().sum::<usize>(), 120);
        h.width = 860.0;
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(floors(&h), was, "every house as high as it was, those beyond the window too");
        // A page written while it is narrow gives a house in sight a floor.
        h.app.doc.garden = vec![121];
        h.frames(300, vec![], Modifiers::NONE);
        let now = h.app.eggs.houses.clone();
        let grew: Vec<_> = now.iter().zip(&was).filter(|(n, w)| n.1 != **w).map(|(n, _)| n.0).collect();
        assert!(grew.len() == 1 && grew[0].left() >= 0.0 && grew[0].right() <= 860.0, "{grew:?}");
        h.width = 1240.0;
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(floors(&h), now.iter().map(|h| h.1).collect::<Vec<_>>(), "nor when it is wide again");
    }

    #[test]
    fn a_window_made_narrower_leaves_every_ship_in_its_place_beside_the_page_and_as_big() {
        let mut h = Harness::new();
        // Six chapters, five of them done.
        h.app.doc.garden = vec![12; 6];
        in_the_theme(&mut h, theme::Theme::Sea, 0.0);
        let beside = |h: &Harness| {
            let page = h.app.last_page_rect;
            let mut ships: Vec<(usize, egui::Vec2, egui::Vec2)> = h.app.eggs.ships.iter().map(|s| {
                let edge = if s.1.center().x < page.center().x { page.left() } else { page.right() };
                (s.0, s.1.center() - egui::pos2(edge, page.bottom()), s.1.size())
            }).collect();
            ships.sort_by_key(|s| s.0);
            ships
        };
        let was = beside(&h);
        assert_eq!(was.len(), 6, "five in the bay and one in the yard");
        h.width = 900.0;
        h.frames(30, vec![], Modifiers::NONE);
        let now = beside(&h);
        for (a, b) in was.iter().zip(&now) {
            assert!(a.0 == b.0 && (a.1 - b.1).length() < 4.0 && (a.2 - b.2).length() < 4.0, "rocking, but where it was: {a:?} {b:?}");
        }
    }

    #[test]
    fn in_the_magic_sea_a_ship_is_built_a_part_a_page_and_sails_out_whole_when_the_next_chapter_begins() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Sea, 0.0);
        // By chapter.
        let ships = |h: &Harness| {
            let mut ships: Vec<_> = h.app.eggs.ships.iter().map(|s| (s.0, s.2, s.3)).collect();
            ships.sort();
            ships
        };
        assert_eq!(ships(&h), [(0, 1, false)], "a keel in the yard for a story of one page");
        let yard = h.app.eggs.ships[0].1;
        assert!(beside_the_page(&h, yard), "on the desk, not on the page: {yard:?}");
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        while h.app.doc.pages() < 3 {
            h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(5));
        }
        h.frames(10, vec![], Modifiers::NONE);
        assert!(h.app.eggs.ships[0].2 < 3, "built in sight: {:?}", ships(&h));
        h.frames(300, vec![], Modifiers::NONE);
        assert_eq!(ships(&h), [(0, 3, false)], "a part for each page");
        assert_eq!(h.app.eggs.ships[0].1, yard, "still in the yard");

        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        h.frames(20, vec![], Modifiers::NONE);
        assert_eq!(ships(&h), [(0, eggs::PARTS, false)], "finished at once, in the yard");
        h.frames((eggs::LAUNCH * 60.0) as usize + 30, vec![], Modifiers::NONE);
        assert_eq!(ships(&h), [(0, eggs::PARTS, true), (1, 1, false)], "launched, and the next ship begun");
        let at = |k: usize| h.app.eggs.ships.iter().find(|s| s.0 == k).unwrap().1;
        assert!(at(0).center().distance(yard.center()) > 100.0 && beside_the_page(&h, at(0)), "lying in the bay: {:?}", at(0));
        assert_eq!(at(1), yard);
    }

    /// Three chapters of a line each, written in `theme`, each settled before the next.
    fn three_chapters(h: &mut Harness, theme: theme::Theme) {
        in_the_theme(h, theme, 0.0);
        for (k, title) in ["Chapter One", "Chapter Two", "Chapter Three"].into_iter().enumerate() {
            if k > 0 {
                h.key(Key::Enter, Modifiers::NONE);
            }
            h.type_text(title);
            h.pick_style("Chapter");
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text("It was nearly midnight.");
            h.frames((eggs::LAUNCH * 60.0) as usize + 300, vec![], Modifiers::NONE);
        }
    }

    /// Make the second chapter's title a paragraph again, and let it settle.
    fn take_away_the_second_title(h: &mut Harness) {
        let at = h.app.doc.chapters(false)[1].at;
        let ctx = h.ctx.clone();
        h.app.set_caret(&ctx, at, false);
        h.pick_style("Normal text");
        assert_eq!(h.app.doc.chapters(false).len(), 2);
        h.frames((eggs::LAUNCH * 60.0) as usize + 300, vec![], Modifiers::NONE);
    }

    #[test]
    fn a_chapter_title_taken_away_leaves_every_plant_as_it_was_in_flower_or_not() {
        let mut h = Harness::new();
        three_chapters(&mut h, theme::Theme::Garden);
        let plants = |h: &Harness| h.app.eggs.plants.iter().map(|p| (p.0.center().x.round(), p.1)).collect::<Vec<_>>();
        let was = plants(&h);
        assert_eq!(was.iter().map(|p| p.1).collect::<Vec<_>>(), [true, true, false], "the chapter being written grows");
        take_away_the_second_title(&mut h);
        assert_eq!(plants(&h), was);
    }

    #[test]
    fn a_chapter_title_taken_away_leaves_every_ship_where_it_was() {
        let mut h = Harness::new();
        // Three chapters: two ships in the bay, the third being built.
        three_chapters(&mut h, theme::Theme::Sea);
        let ships = |h: &Harness| {
            let mut ships: Vec<_> = h.app.eggs.ships.iter().map(|s| (s.0, s.1.center(), s.2, s.3)).collect();
            ships.sort_by_key(|s| s.0);
            ships
        };
        let was = ships(&h);
        assert_eq!(was.iter().map(|s| (s.0, s.3)).collect::<Vec<_>>(), [(0, true), (1, true), (2, false)]);

        // The second title made a paragraph again: no ship goes back to the yard, none leaves it.
        take_away_the_second_title(&mut h);
        let now = ships(&h);
        assert_eq!(now.len(), 3, "{now:?}");
        for (a, b) in was.iter().zip(&now) {
            assert!(a.0 == b.0 && a.2 == b.2 && a.3 == b.3 && a.1.distance(b.1) < 4.0, "as it was: {a:?} {b:?}");
        }
    }

    /// The title "Chapter One" as painted: as it is brought, over its place, and at rest.
    fn title_brought_in(h: &mut Harness) -> (egui::Pos2, egui::Pos2, egui::Pos2) {
        chapter_one(h);
        assert!(h.app.eggs.lift.is_some(), "it came");
        let coming = h.painted_at("Chapter One").expect("the title is drawn");
        let pace = h.app.eggs.lift.unwrap().by.pace();
        h.frames((eggs::OVER * pace * 60.0) as usize + 10, vec![], Modifiers::NONE);
        let over = h.painted_at("Chapter One").unwrap();
        h.frames(((eggs::COURSE - eggs::OVER) * pace * 60.0) as usize + 30, vec![], Modifiers::NONE);
        assert!(h.app.eggs.lift.is_none(), "and went");
        let rest = h.painted_at("Chapter One").unwrap();
        assert!((over.x - rest.x).abs() < 5.0 && over.y <= rest.y, "it is carried over its place: {over:?}, {rest:?}");
        assert!(h.in_page(egui::vec2(0.0, 0.0)).y <= rest.y, "and lies on the page");
        (coming, over, rest)
    }

    #[test]
    fn now_and_then_in_the_magic_city_a_dragon_flies_in_a_new_chapter_title_from_either_side() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::City, 1.0);
        let (coming, _, rest) = title_brought_in(&mut h);
        assert!(coming.x > rest.x + 100.0 && (coming.y - rest.y).abs() < 150.0, "in from the right, near its height: {coming:?}");
        assert!(h.app.eggs.plants.is_empty());
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        let from = h.painted_at("Chapter Two").unwrap();
        h.frames(300, vec![], Modifiers::NONE);
        assert!(from.x < h.painted_at("Chapter Two").unwrap().x - 100.0, "the next from the left: {from:?}");
    }

    #[test]
    fn the_dragon_and_the_balloon_bring_every_new_chapter_title() {
        for (theme, dragon) in [(theme::Theme::City, true), (theme::Theme::Garden, false)] {
            let mut h = Harness::new();
            in_the_theme(&mut h, theme, 0.0);
            h.app.eggs.odds = None;
            for n in ["One", "Two", "Three", "Four", "Five"] {
                h.type_text(&format!("Chapter {n}"));
                h.pick_style("Chapter");
                let by = h.app.eggs.lift.map(|l| l.by);
                assert!(by.is_some_and(|by| matches!(by, eggs::Carrier::Dragon { .. }) == dragon), "Chapter {n} in {theme:?}");
                h.frames((eggs::COURSE * by.unwrap().pace() * 60.0) as usize + 60, vec![], Modifiers::NONE);
                assert!(h.app.eggs.lift.is_none(), "and went");
                h.key(Key::Enter, Modifiers::NONE);
            }
        }
    }

    #[test]
    fn on_a_touch_screen_the_dragon_and_the_balloon_bring_a_title_made_with_a_tap() {
        for theme in [theme::Theme::City, theme::Theme::Garden] {
            let mut h = Harness::new();
            in_the_theme(&mut h, theme, 1.0);
            h.type_text("Chapter One");
            h.tap_widget("Paragraph style");
            h.tap_widget("Chapter");
            let lift = h.app.eggs.lift.expect("it came");
            h.frames((eggs::OVER * lift.by.pace() * 60.0) as usize, vec![], Modifiers::NONE);
            let lift = h.app.eggs.lift.expect("still there over the title's place");
            assert!(lift.duck.is_none(), "{theme:?}: the tap's letting go did not send it away");
            // A tap on the page later does.
            h.click_in_page(egui::vec2(10.0, 10.0));
            assert!(h.app.eggs.lift.is_some_and(|l| l.duck.is_some()), "{theme:?}: the writer went on");
        }
    }

    #[test]
    fn the_dragon_flies_right_out_of_the_window_before_it_is_gone() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::City, 1.0);
        chapter_one(&mut h);
        let claws = |h: &Harness| -> Vec<egui::Pos2> {
            h.painted.iter().filter_map(|cs| match &cs.shape {
                egui::Shape::LineSegment { points, stroke } if stroke.color == eggs::CLAW => Some(points[0]),
                _ => None,
            }).collect()
        };
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(h.width, 900.0));
        let mut last = Vec::new();
        while h.app.eggs.lift.is_some() {
            last = claws(&h);
            h.frames(1, vec![], Modifiers::NONE);
        }
        assert!(!last.is_empty() && last.iter().all(|c| !window.expand(-40.0).contains(*c)), "out of sight: {last:?}");
        let x = last[0].x;
        assert!(x < -100.0 || x > h.width + 100.0, "well past the edge, its tail too: {x}");
    }

    #[test]
    fn the_dragon_holds_the_title_in_its_claws_breathing_fire() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::City, 1.0);
        chapter_one(&mut h);
        h.frames(50, vec![], Modifiers::NONE);
        let title = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "Chapter One" => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        });
        let title = title.expect("the title is drawn");
        let claws: Vec<egui::Pos2> = h.painted.iter().filter_map(|cs| match &cs.shape {
            egui::Shape::LineSegment { points, stroke } if stroke.color == eggs::CLAW => Some(points[0]),
            _ => None,
        }).collect();
        assert_eq!(claws.len(), 6, "two feet of three claws: {claws:?}");
        assert!(claws.iter().all(|c| (c.y - title.top()).abs() < 1.0 && title.x_range().contains(c.x)), "on the title's top: {claws:?} {title:?}");
        assert!(claws.iter().any(|c| c.x < title.center().x) && claws.iter().any(|c| c.x > title.center().x), "either side of its middle");
        let fire = h.painted.iter().any(|cs| matches!(&cs.shape, egui::Shape::Path(p) if eggs::FIRE.contains(&p.fill)));
        assert!(fire, "and fire");
    }

    #[test]
    fn now_and_then_in_the_magic_garden_a_balloon_flies_in_a_new_chapter_title_from_either_side() {
        let mut h = Harness::new();
        in_the_garden(&mut h, 1.0);
        let (coming, _, rest) = title_brought_in(&mut h);
        assert!(coming.x > rest.x + 100.0 && (coming.y - rest.y).abs() < 150.0, "in from the right, near its height: {coming:?}");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        let from = h.painted_at("Chapter Two").unwrap();
        h.frames(300, vec![], Modifiers::NONE);
        assert!(from.x < h.painted_at("Chapter Two").unwrap().x - 100.0, "the next from the left: {from:?}");
    }

    #[test]
    fn the_title_hangs_from_the_balloon_by_ropes_tied_to_its_ends() {
        let mut h = Harness::new();
        in_the_garden(&mut h, 1.0);
        chapter_one(&mut h);
        h.frames(50, vec![], Modifiers::NONE);
        let title = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "Chapter One" => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        });
        let title = title.expect("the title is drawn");
        let ropes: Vec<[egui::Pos2; 2]> = h.painted.iter().filter_map(|cs| match &cs.shape {
            egui::Shape::LineSegment { points, stroke } if stroke.color == eggs::ROPE => Some(*points),
            _ => None,
        }).collect();
        for end in [title.left_top(), title.right_top()] {
            assert!(ropes.iter().any(|r| r[1].distance(end) < 1.0), "a rope tied to {end:?}: {ropes:?}");
        }
        // And the other ends of those ropes are at the basket, above the middle of the title.
        let tied: Vec<_> = ropes.iter().filter(|r| r[1].y == title.top()).collect();
        let basket = (tied[0][0].x + tied[1][0].x) / 2.0;
        assert!((basket - title.center().x).abs() < 1.0 && tied[0][0].y < title.top(), "{basket} over {:?}", title.center());
    }

    #[test]
    fn going_on_writing_while_a_title_is_brought_sets_it_down_at_once() {
        for t in [theme::Theme::City, theme::Theme::Garden] {
            let mut h = Harness::new();
            in_the_theme(&mut h, t, 1.0);
            chapter_one(&mut h);
            h.frames(30, vec![], Modifiers::NONE);
            h.type_text("!");
            let set = h.painted_at("Chapter One!").expect("the title is drawn");
            h.frames(120, vec![], Modifiers::NONE);
            assert!(h.app.eggs.lift.is_none(), "{t:?}");
            assert_eq!(h.painted_at("Chapter One!"), Some(set), "{t:?}: it was in its place at once");
            assert_eq!(h.app.doc.flow.text, "Chapter One!\n");
        }
    }

    #[test]
    fn print_shows_nothing_the_magic_themes_hide_nor_what_brings_a_title() {
        let mut h = Harness::new();
        chapter_one(&mut h);
        let ctx = h.ctx.clone();
        let plain = h.app.pdf(&ctx, 0..=0).unwrap();
        for t in theme::Theme::ALL.into_iter().filter(|t| t.magic()) {
            let mut g = Harness::new();
            in_the_theme(&mut g, t, 1.0);
            chapter_one(&mut g);
            g.frames(70, vec![], Modifiers::NONE);
            let e = &g.app.eggs;
            let drawn = !(e.plants.is_empty() && e.houses.is_empty() && e.ships.is_empty() && e.forest.is_none() && e.reef.is_none())
                || e.snow.is_some() || e.vineyard.is_some();
            assert!(drawn && (g.app.eggs.lift.is_some() || eggs::Carrier::of(t).is_none()), "{t:?}");
            let ctx = g.ctx.clone();
            assert!(g.app.pdf(&ctx, 0..=0).unwrap() == plain, "{t:?}");
        }
    }

    #[test]
    fn in_the_magic_forest_each_page_lights_a_lantern_in_the_swarm() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Forest, 0.0);
        let seen = |h: &Harness| h.app.eggs.forest.clone().expect("the forest is there");
        assert_eq!(seen(&h).lanterns.len(), 1, "a lantern for the first page");
        assert!(seen(&h).hung.is_empty(), "no big lantern yet");
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(220));
        let pages = h.app.doc.pages();
        assert!(pages >= 4, "pages: {pages}");
        h.frames(30, vec![], Modifiers::NONE);
        let rising = seen(&h).lanterns.last().copied().unwrap();
        h.frames(200, vec![], Modifiers::NONE);
        let forest = seen(&h);
        assert_eq!(forest.lanterns.len(), pages, "a lantern a page");
        assert!(forest.lanterns.last().unwrap().y < rising.y - 50.0, "the newest rose from the floor into the swarm");
        assert!(h.app.eggs.lift.is_none(), "nothing brings a title");

        // The swarm drifts; taking the pages away puts out no lantern.
        let was = forest.lanterns[0];
        h.wait(10.0);
        assert!(seen(&h).lanterns[0] != was, "the swarm drifts");
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(seen(&h).lanterns.len(), pages);
    }

    #[test]
    fn in_the_magic_forest_a_chapter_s_swarm_becomes_a_big_lantern_in_the_trees_near_the_page() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Forest, 1.0);
        let seen = |h: &Harness| h.app.eggs.forest.clone().unwrap();
        chapter_one(&mut h);
        assert!(h.app.eggs.lift.is_none(), "nothing brings a title");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(100));
        h.frames(150, vec![], Modifiers::NONE);
        assert!(seen(&h).lanterns.len() >= 2, "a lantern a page of the chapter");
        for (n, lanterns) in [("Two", 1), ("Three", 2)] {
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text(&format!("Chapter {n}"));
            h.pick_style("Chapter");
            h.frames(30, vec![], Modifiers::NONE);
            assert!(!seen(&h).flowing.is_empty(), "Chapter {n}: the swarm flies to the trees");
            h.frames((eggs::forest::MERGE * 60.0) as usize + 10, vec![], Modifiers::NONE);
            let forest = seen(&h);
            assert!(forest.flowing.is_empty() && forest.lanterns.len() == 1, "Chapter {n}: into the trees, and a new swarm begun");
            assert_eq!(forest.hung.len(), lanterns, "Chapter {n}: a big lantern for each chapter before");
            assert!(forest.hung.iter().all(|l| l.1 == 1.0), "Chapter {n}: lit");
        }
        let page = h.app.last_page_rect;
        let hooks: Vec<egui::Pos2> = seen(&h).hung.iter().map(|l| l.0).collect();
        assert!((hooks[0].x < page.left()) != (hooks[1].x < page.left()), "on trees on either side of the page");
        let near = |p: &egui::Pos2| (p.x - page.left()).abs().min((p.x - page.right()).abs());
        assert!(hooks.iter().all(|p| near(p) < 330.0), "close to the page: {hooks:?}");

        // Picked again, the theme shows it as it stands at once.
        let ctx = h.ctx.clone();
        h.app.themes.choose(&ctx, theme::Theme::Sea);
        h.frames(2, vec![], Modifiers::NONE);
        h.app.themes.choose(&ctx, theme::Theme::Forest);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(seen(&h).hung.len() == 2 && seen(&h).hung.iter().all(|l| l.1 == 1.0) && seen(&h).flowing.is_empty());
    }

    #[test]
    fn in_the_magic_reef_each_page_grows_the_chapter_s_coral_a_branch_beside_the_page() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Reef, 0.0);
        let seen = |h: &Harness| h.app.eggs.reef.clone().expect("the reef is there");
        assert_eq!(seen(&h).corals.iter().map(|c| c.1).collect::<Vec<_>>(), [1], "a branch for the first page");
        assert!(seen(&h).fish.is_empty(), "no fish yet");
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(220));
        let pages = h.app.doc.pages();
        assert!(pages >= 4, "pages: {pages}");
        h.frames(20, vec![], Modifiers::NONE);
        let growing = seen(&h).corals[0];
        assert!(growing.1 < pages, "growing in sight: {growing:?}");
        h.frames((eggs::reef::GROW * 60.0) as usize * pages, vec![], Modifiers::NONE);
        let coral = seen(&h).corals[0];
        assert_eq!(coral.1, pages, "a branch a page");
        // Bigger, though not always taller: tube sponges grow side by side.
        let bigger = coral.0.contains_rect(growing.0) && coral.0.area() > growing.0.area();
        assert!(bigger && beside_the_page(&h, coral.0), "bigger, on the desk: {coral:?} {growing:?}");
        assert!(!coral.2, "its polyps closed while its chapter is written");

        // Taking the pages away takes no branch off.
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(seen(&h).corals[0].1, pages);
    }

    #[test]
    fn a_long_story_s_reef_grows_in_rows_further_back_and_a_narrower_window_moves_no_coral() {
        let mut h = Harness::new();
        // Sixteen chapters, fifteen of them done.
        h.app.doc.garden = vec![6; 16];
        in_the_theme(&mut h, theme::Theme::Reef, 0.0);
        let corals = h.app.eggs.reef.clone().unwrap().corals;
        assert_eq!(corals.len(), 16);
        assert!(corals.iter().all(|c| beside_the_page(&h, c.0) && c.0.left() >= 0.0 && c.0.right() <= 1240.0), "on the desk: {corals:?}");
        let floor = |row: usize| corals.iter().filter(|c| c.3 == row).map(|c| c.0.bottom()).fold(f32::NAN, f32::max);
        assert!(corals[0].3 == 0 && corals[15].3 > 0, "the front row first, then behind: {corals:?}");
        assert!(floor(1) < floor(0) - 15.0, "further back, further up the sand");
        // The rocks and seagrass are nearest the writer: painted after every coral and fish.
        let at = |is: &dyn Fn(&egui::Shape) -> bool| h.painted.iter().enumerate().filter(|(_, cs)| is(&cs.shape)).map(|(i, _)| i).collect::<Vec<_>>();
        let fish = at(&|s| matches!(s, egui::Shape::Circle(c) if c.fill == eggs::reef::EYE));
        let grass = at(&|s| matches!(s, egui::Shape::LineSegment { stroke, .. } if eggs::reef::GRASS.contains(&stroke.color)));
        assert!(!fish.is_empty() && !grass.is_empty() && fish.iter().max() < grass.iter().min(), "seagrass in front of every fish");

        // A narrower window leaves each coral where it stands beside the page.
        let beside = |h: &Harness| {
            let page = h.app.last_page_rect;
            h.app.eggs.reef.clone().unwrap().corals.iter().map(|c| {
                let edge = if c.0.center().x < page.center().x { page.left() } else { page.right() };
                (c.0.center() - egui::pos2(edge, page.bottom()), c.3)
            }).collect::<Vec<_>>()
        };
        let was = beside(&h);
        h.width = 900.0;
        h.frames(30, vec![], Modifiers::NONE);
        for (a, b) in was.iter().zip(beside(&h)) {
            assert!(a.1 == b.1 && (a.0 - b.0).length() < 4.0, "where it was: {a:?} {b:?}");
        }
    }

    #[test]
    fn in_the_magic_reef_an_octopus_swims_down_from_above_with_each_new_chapter_title() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Reef, 1.0);
        let page = h.app.last_page_rect;
        let mut sides = Vec::new();
        for n in ["One", "Two"] {
            // Some way down the page, with room above it.
            h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(20));
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text(&format!("Chapter {n}"));
            h.pick_style("Chapter");
            let lift = h.app.eggs.lift.expect("it came");
            let eggs::Carrier::Octopus { right } = lift.by else { panic!("{:?}", lift.by) };
            sides.push(right);
            let title = format!("Chapter {n}");
            assert!(h.painted_at(&title).is_some_and(|p| p.y < 0.0), "{n}: the title comes from above the window");
            h.frames((eggs::OVER * lift.by.pace() * 60.0) as usize, vec![], Modifiers::NONE);
            let o = eggs::reef::octopus_at(right, eggs::pose_of(lift.by, eggs::OVER * lift.by.pace(), None), h.app.eggs.place.unwrap(), page, h.app.eggs.desk);
            let held = h.painted_at(&title).expect("the title shows");
            assert!(o.body.y > 0.0 && o.body.y < held.y, "{n}: in sight, above the title it holds: {o:?} {held:?}");
            let skin = |h: &Harness| h.painted.iter().any(|cs| matches!(&cs.shape, egui::Shape::Circle(c) if c.fill == eggs::reef::OCTOPUS));
            assert!(skin(&h), "{n}: the octopus is drawn");
            h.frames((eggs::COURSE * lift.by.pace() * 60.0) as usize, vec![], Modifiers::NONE);
            assert!(h.app.eggs.lift.is_none() && !skin(&h), "{n}: gone back up");
            let set = h.painted_at(&title).expect("the title in its place");
            assert!(held.y < set.y - 20.0, "{n}: held up above its place: {held:?} {set:?}");
            h.key(Key::Enter, Modifiers::NONE);
        }
        assert!(sides[0] != sides[1], "the next from the other side");
    }

    #[test]
    fn in_the_magic_reef_a_chapter_s_coral_spawns_and_fish_come_to_live_about_it_when_the_next_begins() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Reef, 1.0);
        let seen = |h: &Harness| h.app.eggs.reef.clone().unwrap();
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(100));
        h.frames(240, vec![], Modifiers::NONE);
        let first = seen(&h).corals[0];
        for (n, corals) in [("Two", 2), ("Three", 3)] {
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text(&format!("Chapter {n}"));
            h.pick_style("Chapter");
            h.frames(60, vec![], Modifiers::NONE);
            let reef = seen(&h);
            assert_eq!(reef.corals.len(), corals, "Chapter {n}: a new coral begun");
            assert!(reef.spawn > 0, "Chapter {n}: the coral before spawns");
            h.frames((eggs::reef::SPAWN * 60.0) as usize + 10, vec![], Modifiers::NONE);
            let reef = seen(&h);
            assert_eq!(reef.spawn, 0, "Chapter {n}: spawned");
            assert!(reef.corals[..corals - 1].iter().all(|c| c.2) && !reef.corals[corals - 1].2, "Chapter {n}: open once done");
            assert!(reef.fish.len() >= corals - 1, "Chapter {n}: fish about each coral done: {:?}", reef.fish);
        }
        assert_eq!(seen(&h).corals[0].1, first.1, "the first coral as it was");
        let page = h.app.last_page_rect;
        let corals = seen(&h).corals;
        assert!(corals[0].0.center().x < page.left() && corals[1].0.center().x > page.right(), "on either side of the page");
        let fish = seen(&h).fish[0];
        h.wait(3.0);
        assert!(seen(&h).fish[0] != fish, "the fish swim");

        // Picked again, the theme shows it as it stands at once.
        let ctx = h.ctx.clone();
        h.app.themes.choose(&ctx, theme::Theme::Forest);
        h.frames(2, vec![], Modifiers::NONE);
        h.app.themes.choose(&ctx, theme::Theme::Reef);
        h.frames(2, vec![], Modifiers::NONE);
        let reef = seen(&h);
        assert!(reef.corals.len() == 3 && reef.spawn == 0 && reef.corals[0].2 && reef.corals[0].1 == first.1);
    }

    const SENTENCE: &str = "It was nearly midnight and the Prime Minister sat alone in his office. ";

    #[test]
    fn in_the_magic_snow_each_page_cuts_a_block_out_of_the_lake_for_the_chapter_s_igloo() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Snow, 0.0);
        let seen = |h: &Harness| h.app.eggs.snow.clone().expect("the hillside is there");
        assert_eq!(seen(&h).igloos.iter().map(|f| f.1).collect::<Vec<_>>(), [1], "a brick for the first page");
        let lake = h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Mesh(m) if m.vertices.iter().any(|v| v.color == eggs::snow::LAKE_FAR) => Some(m.calc_bounds()),
            _ => None,
        }).expect("the lake");
        let (page, window) = (h.app.last_page_rect, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(h.width, h.height)));
        assert!(window.contains_rect(lake) && lake.left() < page.left() - 100.0 && lake.right() > page.right() + 100.0, "the whole lake in the window, either side of the page: {lake:?} {page:?}");
        h.type_text(&SENTENCE.repeat(220));
        let pages = h.app.doc.pages();
        assert!(pages >= 4, "pages: {pages}");
        h.frames(20, vec![], Modifiers::NONE);
        let hill = seen(&h);
        assert!(hill.igloos[0].1 < pages, "cut in sight");
        let foot = hill.igloos[0].0.bottom();
        let mut lowest = f32::MIN;
        for _ in 0..(eggs::snow::HANG * 60.0) as usize {
            h.frames(1, vec![], Modifiers::NONE);
            lowest = lowest.max(seen(&h).coming.map_or(f32::MIN, |p| p.y));
        }
        assert!(lowest > foot + 15.0, "out of the lake at the foot of the desk, below the igloo: {lowest} {foot}");
        h.frames((eggs::snow::HANG * 60.0) as usize * pages, vec![], Modifiers::NONE);
        let hill = seen(&h);
        let igloo = hill.igloos[0];
        assert_eq!(igloo.1, pages, "a brick a page");
        assert!(beside_the_page(&h, igloo.0) && igloo.2 == 0.0 && hill.lit == 0 && hill.coming.is_none(), "an igloo beside the page while its chapter is written: {igloo:?}");
        let warm = |h: &Harness| h.painted.iter().any(|cs| matches!(&cs.shape, egui::Shape::Mesh(m) if m.vertices.iter().any(|v| v.color.r() as i32 > v.color.b() as i32 + 60 && v.color.a() > 60)));
        assert!(!warm(&h), "dark while it is built");

        // Taking the pages away takes no block off.
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(seen(&h).igloos[0].1, pages, "no brick taken out");
    }

    #[test]
    fn in_the_magic_snow_a_chapter_s_igloo_is_finished_and_lit_when_the_next_begins() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Snow, 1.0);
        let seen = |h: &Harness| h.app.eggs.snow.clone().unwrap();
        chapter_one(&mut h);
        assert!(h.app.eggs.lift.is_none(), "nothing brings the title");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&SENTENCE.repeat(100));
        h.frames(400, vec![], Modifiers::NONE);
        let first = seen(&h).igloos[0];
        let warm = |h: &Harness| h.painted.iter().filter(|cs| matches!(&cs.shape, egui::Shape::Mesh(m) if m.vertices.iter().any(|v| v.color.r() as i32 > v.color.b() as i32 + 60 && v.color.a() == 255))).count();
        for (n, chapters) in [("Two", 2), ("Three", 3)] {
            let was = warm(&h);
            let built = seen(&h).igloos[chapters - 2];
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text(&format!("Chapter {n}"));
            h.pick_style("Chapter");
            assert!(h.app.eggs.lift.is_none(), "Chapter {n}: nothing brings the title");
            h.frames((eggs::snow::FINISH * 60.0 * 0.3) as usize, vec![], Modifiers::NONE);
            let hill = seen(&h);
            assert!(hill.igloos.len() == chapters && hill.finishing, "Chapter {n}: the igloo before being finished");
            assert!(hill.igloos[chapters - 2].2 > 0.0 && hill.igloos[chapters - 2].2 < 0.5 && warm(&h) == was, "Chapter {n}: not lit yet: {:?}", hill.igloos);
            h.frames((eggs::snow::FINISH * 60.0 * 0.7) as usize + 10, vec![], Modifiers::NONE);
            let hill = seen(&h);
            let done = hill.igloos[chapters - 2];
            assert!(!hill.finishing && done.2 == 1.0 && hill.lit == chapters - 1, "Chapter {n}: every igloo before lit: {:?}", hill.igloos);
            assert!(warm(&h) > was, "Chapter {n}: a warm light inside");
            assert!(done.0.height() > built.0.height() && (done.0.bottom() - built.0.bottom()).abs() < 2.0, "Chapter {n}: finished, in its place: {:?} {:?}", done.0, built.0);
            assert!(hill.igloos[chapters - 1].2 == 0.0, "Chapter {n}: the new chapter's igloo begun");
        }
        assert_eq!(seen(&h).igloos[0].1, first.1, "the first as it was built");

        // Picked again, the theme shows it as it stands at once.
        let ctx = h.ctx.clone();
        h.app.themes.choose(&ctx, theme::Theme::Reef);
        h.frames(2, vec![], Modifiers::NONE);
        h.app.themes.choose(&ctx, theme::Theme::Snow);
        h.frames(2, vec![], Modifiers::NONE);
        let hill = seen(&h);
        assert!(hill.igloos.len() == 3 && hill.lit == 2 && !hill.finishing && hill.coming.is_none() && hill.igloos[0].1 == first.1);
    }

    #[test]
    fn a_long_story_s_igloos_are_spread_beside_the_page_and_a_narrower_window_moves_none() {
        let mut h = Harness::new();
        // Twenty chapters, nineteen of them done.
        h.app.doc.garden = vec![6; 20];
        in_the_theme(&mut h, theme::Theme::Snow, 0.0);
        let igloos = |h: &Harness| h.app.eggs.snow.clone().unwrap().igloos;
        let all = igloos(&h);
        let desk = h.app.eggs.desk;
        assert_eq!(all.len(), 20);
        assert!(all.iter().all(|f| beside_the_page(&h, f.0) && desk.contains_rect(f.0)), "on the desk beside the page: {all:?}");
        let mut heights: Vec<i32> = all.iter().map(|f| (f.0.bottom() / 10.0).round() as i32).collect();
        heights.sort();
        heights.dedup();
        assert!(heights.len() >= 3, "near and far, not in a row: {heights:?}");
        // A narrower window leaves each where it is beside the page.
        let beside = |h: &Harness| {
            let page = h.app.last_page_rect;
            igloos(h).iter().map(|f| f.0.center_bottom() - egui::pos2(if f.0.center().x < page.center().x { page.left() } else { page.right() }, page.bottom())).collect::<Vec<_>>()
        };
        let was = beside(&h);
        h.width = 900.0;
        h.frames(30, vec![], Modifiers::NONE);
        for (a, b) in was.iter().zip(beside(&h)) {
            assert!((*a - b).length() < 4.0, "where it was: {a:?} {b:?}");
        }
    }

    #[test]
    fn zooming_out_stops_at_half_the_fitting_zoom_even_when_the_window_grows() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let fit = |h: &Harness| {
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(h.width, h.height));
            h.app.fitting_zoom(area)
        };
        for _ in 0..40 {
            h.key(Key::Minus, Modifiers::COMMAND);
        }
        h.frames(2, vec![], Modifiers::NONE);
        let least = fit(&h) * view::LEAST;
        assert!((h.app.zoom - least).abs() < 1e-3, "no further out than half the fit: {} {least}", h.app.zoom);
        // A bigger window fits the page bigger: zoomed out, it stays no further out than half that.
        h.width *= 1.6;
        h.height *= 1.6;
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.app.zoom >= fit(&h) * view::LEAST - 1e-3, "{} {}", h.app.zoom, fit(&h));
    }

    #[test]
    fn zooming_in_on_the_magic_snow_brings_the_whole_hillside_nearer_not_the_igloos_alone() {
        let mut h = Harness::new();
        h.app.doc.garden = vec![6; 6];
        in_the_theme(&mut h, theme::Theme::Snow, 0.0);
        let moon = |h: &Harness| h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Circle(c) if c.fill == eggs::snow::MOON => Some(c.radius),
            _ => None,
        }).expect("the moon");
        let trees = |h: &Harness| h.app.eggs.snow.clone().unwrap().igloos.iter().map(|f| f.0).collect::<Vec<_>>();
        let foot = |h: &Harness| {
            let page = h.app.last_page_rect;
            let ground = trees(h)[0].bottom();
            egui::pos2(page.center().x, ground)
        };
        let (was_moon, was_trees, was_foot) = (moon(&h), trees(&h), foot(&h));
        for _ in 0..3 {
            h.key(Key::Equals, Modifiers::COMMAND);
        }
        h.frames(30, vec![], Modifiers::NONE);
        let z = moon(&h) / was_moon;
        assert!(z > 1.2, "the hillside nearer: {z}");
        for (a, b) in was_trees.iter().zip(trees(&h)) {
            assert!((b.height() / a.height() - z).abs() < 0.02, "each igloo as much bigger as the hillside: {} {z}", b.height() / a.height());
            let (from, to) = (a.center() - was_foot, b.center() - foot(&h));
            assert!((to - from * z).length() < 3.0, "and as much further from the foot of the page: {from:?} {to:?} {z}");
        }
    }

    /// The height the garden's first plant was drawn at, once grown.
    fn first_plant(h: &mut Harness) -> f32 {
        h.frames(200, vec![], Modifiers::NONE);
        h.app.eggs.plants[0].0.height()
    }

    #[test]
    fn a_chapter_taken_out_keeps_its_plant_and_every_plant_stays_as_it_was() {
        let mut h = Harness::new();
        in_the_garden(&mut h, 0.0);
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("It was dark.\n");
        let two = h.app.caret;
        h.type_text("Chapter Two");
        h.pick_style("Chapter");
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text("The next morning.");
        h.frames(10, vec![], Modifiers::NONE);
        assert_eq!(h.app.eggs.plants.len(), 2);
        // The second chapter taken out, title and all.
        let ctx = h.ctx.clone();
        let end = h.app.doc.total_chars() - 1;
        h.app.replace_range(&ctx, two, end, "");
        h.frames(10, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.chapters(false).len(), 1);
        // Still two plants: the first keeps its flower, the second grows on for the next chapter.
        assert_eq!(h.app.eggs.plants.iter().map(|p| p.1).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn a_story_opened_again_shows_its_chapters_and_pages_as_they_are_not_as_they_once_were() {
        let dir = test_dir("garden");
        let path = dir.join("story.caprice");
        // Three chapters written, then two of them taken out again: while it is open, all three stay.
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Snow, 0.0);
        for n in ["One", "Two", "Three"] {
            h.type_text(&format!("Chapter {n}"));
            h.pick_style("Chapter");
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text(&SENTENCE.repeat(60));
            h.key(Key::Enter, Modifiers::NONE);
        }
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.garden.len(), 3);
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.type_text("Only this is left.");
        h.frames(30, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.garden.len(), 3, "nothing comes down while it is open");
        assert_eq!(h.app.eggs.snow.clone().unwrap().igloos.len(), 3);
        h.app.save_to(path.clone());
        assert!(!std::fs::read_to_string(&path).unwrap().contains(r#""garden""#), "not kept in the file");

        // Opened again: one igloo, for the one page it has, and the next page is the next brick.
        let mut other = Harness::new();
        in_the_theme(&mut other, theme::Theme::Snow, 0.0);
        let ctx = other.ctx.clone();
        other.app.open_path(&ctx, path.clone());
        other.frames(2, vec![], Modifiers::NONE);
        assert!(!other.app.unsaved(), "nothing to save for it");
        assert_eq!(other.app.doc.garden, [1], "as it is now");
        let hill = other.app.eggs.snow.clone().unwrap();
        assert!(hill.igloos.len() == 1 && hill.igloos[0].1 == 1, "{:?}", hill.igloos);
        while other.app.doc.pages() == 1 {
            other.type_text(&SENTENCE.repeat(10));
        }
        other.frames((eggs::snow::HANG * 60.0) as usize * 3, vec![], Modifiers::NONE);
        assert!(other.app.eggs.snow.clone().unwrap().igloos[0].1 > 1, "a page added is a brick more at once");

        // A file from before still holds what it once had: that is no longer read.
        let mut old: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        old["garden"] = serde_json::json!([9, 9, 9]);
        std::fs::write(&path, old.to_string()).unwrap();
        let mut older = Harness::new();
        older.frames(3, vec![], Modifiers::NONE);
        let ctx = older.ctx.clone();
        older.app.open_path(&ctx, path.clone());
        older.frames(2, vec![], Modifiers::NONE);
        assert_eq!(older.app.doc.garden, [1], "an older file's garden left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_story_opened_shows_what_it_has_grown_at_once_rather_than_growing_it_again() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Snow, 0.0);
        for n in ["One", "Two", "Three"] {
            h.type_text(&format!("Chapter {n}"));
            h.pick_style("Chapter");
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text(&SENTENCE.repeat(60));
            h.key(Key::Enter, Modifiers::NONE);
        }
        h.frames(30, vec![], Modifiers::NONE);
        let mut o = h.reopened("garden-at-once");
        o.app.themes.theme = theme::Theme::Snow;
        // In the browser its pages are counted only once its fonts have come, a few frames on:
        // until then it is drawn with nothing counted (here, as if counted already).
        o.app.doc.garden.clear();
        o.app.eggs.measured = Some((o.app.story_id.clone(), o.app.doc.version, o.app.doc.spans.len()));
        o.frames(3, vec![], Modifiers::NONE);
        assert_eq!(o.app.eggs.snow.clone().unwrap().igloos.len(), 1, "nothing counted yet");
        o.app.eggs.measured = None;
        o.frames(1, vec![], Modifiers::NONE);
        let hill = o.app.eggs.snow.clone().unwrap();
        assert!(hill.igloos.len() == 3 && !hill.finishing && hill.coming.is_none() && hill.lit == 2, "all there at once, nothing growing: {hill:?}");
        assert_eq!(hill.igloos.iter().map(|i| i.1 as u32).collect::<Vec<_>>(), o.app.doc.garden, "every brick laid");
    }

    #[test]
    fn in_the_magic_vineyard_each_page_grows_a_bunch_of_grapes_on_the_chapter_s_vines() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::Vineyard, 0.0);
        let seen = |h: &Harness| h.app.eggs.vineyard.clone().expect("the vineyard is there");
        assert_eq!(seen(&h).plots.iter().map(|p| p.1).collect::<Vec<_>>(), [1], "a bunch for the first page");
        h.type_text(&SENTENCE.repeat(220));
        let pages = h.app.doc.pages();
        assert!(pages >= 4, "pages: {pages}");
        h.frames(20, vec![], Modifiers::NONE);
        assert!(seen(&h).plots[0].1 < pages, "grown in sight");
        // A tenth of a second's growth a frame at most: two frames a wait, fewer frames than a 60th each.
        for _ in 0..(eggs::vineyard::RIPEN * 10.0) as usize * pages {
            h.wait(0.1);
        }
        let plot = seen(&h).plots[0];
        assert_eq!(plot.1, pages, "a bunch a page");
        assert!(beside_the_page(&h, plot.0) && plot.2 == 0.0 && seen(&h).fallen == 0, "beside the page, green while its chapter is written: {plot:?}");

        // Taking the pages away takes no bunch off.
        h.key(Key::A, Modifiers::COMMAND);
        h.key(Key::Backspace, Modifiers::NONE);
        h.frames(60, vec![], Modifiers::NONE);
        assert_eq!(seen(&h).plots[0].1, pages);
    }

    #[test]
    fn in_the_magic_vineyard_the_stretch_before_turns_and_drops_its_leaves_when_a_chapter_begins() {
        let mut h = Harness::new();
        // Its grapes there as the theme is picked, rather than grown for a while.
        h.app.doc.garden = vec![4];
        in_the_theme(&mut h, theme::Theme::Vineyard, 1.0);
        let seen = |h: &Harness| h.app.eggs.vineyard.clone().unwrap();
        chapter_one(&mut h);
        h.key(Key::Enter, Modifiers::NONE);
        h.type_text(&SENTENCE.repeat(30));
        for (n, plots) in [("Two", 2), ("Three", 3)] {
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text(&format!("Chapter {n}"));
            h.pick_style("Chapter");
            h.frames(10, vec![], Modifiers::NONE);
            let v = seen(&h);
            let grapes = v.plots[plots - 2].1;
            assert!(grapes >= 2 && v.turning == Some(plots - 2) && v.plots[plots - 2].2 < 0.1, "Chapter {n}: the stretch before full, about to turn: {v:?}");
            assert!(v.plots.len() == plots && v.plots[plots - 1].2 == 0.0, "Chapter {n}: a new stretch, green");
            let (mut was, mut fell) = (0.0, false);
            for _ in 0..(eggs::vineyard::TURN * 4.0) as usize {
                h.wait(0.25);
                let v = seen(&h);
                assert!(v.plots[plots - 2].2 >= was && v.plots[plots - 2].1 == grapes, "Chapter {n}: turning, its grapes kept");
                fell |= v.falling > 0;
                was = v.plots[plots - 2].2;
            }
            assert!(fell, "Chapter {n}: leaves falling");
            h.wait(1.0);
            let v = seen(&h);
            assert!(v.turning.is_none() && v.falling == 0 && v.plots[..plots - 1].iter().all(|p| p.2 == 1.0 && p.1 >= 2), "Chapter {n}: every stretch before turned, its grapes kept: {v:?}");
            assert!(v.fallen > 0 && v.plots[plots - 1].1 >= 1, "Chapter {n}: leaves in the grass, grapes growing on the new stretch");
            h.type_text(&SENTENCE.repeat(100));
            for _ in 0..30 {
                h.wait(0.1);
            }
        }

        // Picked again, the theme shows it as it stands at once.
        let ctx = h.ctx.clone();
        h.app.themes.choose(&ctx, theme::Theme::Snow);
        h.frames(2, vec![], Modifiers::NONE);
        h.app.themes.choose(&ctx, theme::Theme::Vineyard);
        h.frames(2, vec![], Modifiers::NONE);
        let v = seen(&h);
        assert!(v.turning.is_none() && v.falling == 0 && v.plots.len() == 3 && v.plots[0].2 == 1.0 && v.plots[1].2 == 1.0 && v.plots[2].2 == 0.0, "{v:?}");
    }

    #[test]
    fn a_long_story_s_vines_are_beside_the_page_and_zooming_brings_the_whole_vineyard_nearer() {
        let mut h = Harness::new();
        h.app.doc.garden = vec![6; 12];
        in_the_theme(&mut h, theme::Theme::Vineyard, 0.0);
        let plots = |h: &Harness| h.app.eggs.vineyard.clone().unwrap().plots.iter().map(|p| p.0).collect::<Vec<_>>();
        let all = plots(&h);
        let desk = h.app.eggs.desk;
        assert_eq!(all.len(), 12);
        assert!(all.iter().all(|p| beside_the_page(&h, *p)), "beside the page: {all:?}");
        assert!(all.iter().filter(|p| desk.contains_rect(**p)).count() >= 6, "most on the desk: {all:?}");
        let sun = |h: &Harness| h.painted.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Circle(c) if c.fill == eggs::country::SUN => Some(c.radius),
            _ => None,
        }).expect("the sun");
        let was = sun(&h);
        for _ in 0..3 {
            h.key(Key::Equals, Modifiers::COMMAND);
        }
        h.frames(30, vec![], Modifiers::NONE);
        let z = sun(&h) / was;
        assert!(z > 1.2, "the vineyard nearer: {z}");
        for (a, b) in all.iter().zip(plots(&h)) {
            assert!((b.height() / a.height() - z).abs() < 0.02, "each stretch as much bigger: {} {z}", b.height() / a.height());
        }
    }

    #[test]
    fn a_magic_theme_picked_again_shows_at_once_what_the_story_grew_meanwhile() {
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::City, 0.0);
        in_the_garden(&mut h, 0.0);
        let sentence = "It was nearly midnight and the Prime Minister sat alone in his office. ";
        h.type_text(&sentence.repeat(220));
        let pages = h.app.doc.pages();
        assert!(pages >= 4, "pages: {pages}");
        let floors = |h: &Harness| h.app.eggs.houses.iter().map(|h| h.1).sum::<usize>();

        // Picked again, each shows the story as it stands, not how it got there.
        let ctx = h.ctx.clone();
        h.app.themes.choose(&ctx, theme::Theme::City);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(floors(&h), pages, "every floor at once");
        assert!(h.app.eggs.light.is_none(), "none of them being built");
        h.app.themes.choose(&ctx, theme::Theme::Sea);
        h.frames(2, vec![], Modifiers::NONE);
        h.type_text(&sentence.repeat(220));
        h.app.themes.choose(&ctx, theme::Theme::City);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(floors(&h), h.app.doc.pages(), "and the floors added meanwhile");
        h.app.themes.choose(&ctx, theme::Theme::Garden);
        h.frames(2, vec![], Modifiers::NONE);
        let grown = h.app.eggs.plants[0].0.height();
        h.frames(200, vec![], Modifiers::NONE);
        assert_eq!(h.app.eggs.plants[0].0.height(), grown, "the plant grown at once");
        h.app.themes.choose(&ctx, theme::Theme::Sea);
        h.frames(2, vec![], Modifiers::NONE);
        let parts = (h.app.doc.pages()).min(eggs::PARTS);
        assert_eq!(h.app.eggs.ships.iter().map(|s| s.2).collect::<Vec<_>>(), [parts], "the ship built at once");
    }

    #[test]
    fn a_chapter_added_to_a_story_opened_again_grows_a_plant_in_sight_above_the_page_bar() {
        let dir = test_dir("garden-reopened");
        let path = dir.join("story.caprice");
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        for title in ["Chapter One", "Chapter Two"] {
            h.type_text(title);
            h.pick_style("Chapter");
            h.key(Key::Enter, Modifiers::NONE);
            h.type_text("Words of the chapter.");
            h.key(Key::Enter, Modifiers::NONE);
        }
        h.frames(3, vec![], Modifiers::NONE);
        h.app.save_to(path.clone());

        // Opened again in the Magic City, a chapter added, then the Magic Garden picked.
        let mut h = Harness::new();
        in_the_theme(&mut h, theme::Theme::City, 0.0);
        let ctx = h.ctx.clone();
        h.app.open_path(&ctx, path.clone());
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.garden.len(), 2, "two chapters, two plants: {:?}", h.app.doc.garden);
        h.key(Key::End, Modifiers::COMMAND);
        h.type_text("Chapter Three");
        h.frames(3, vec![], Modifiers::NONE);
        // The title written first, then made one: nothing typed since.
        h.pick_style("Chapter");
        h.frames(3, vec![], Modifiers::NONE);
        h.app.themes.choose(&ctx, theme::Theme::Garden);
        h.wait(1.0);
        h.frames(200, vec![], Modifiers::NONE);
        assert_eq!(h.app.doc.chapters(false).len(), 3);
        assert_eq!(h.app.eggs.plants.len(), 3, "a plant for the new chapter: {:?}", h.app.doc.garden);
        // Chapters of a page each: their plants are short, but none is hidden behind the page bar.
        let bar = h.app.bar_rect(h.ctx.content_rect(), h.app.bar.side);
        for (plant, _) in &h.app.eggs.plants {
            assert!(plant.top() < bar.top() - 20.0, "in sight above the page bar at {}: {plant:?}", bar.top());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_story_opened_before_its_font_has_come_grows_its_garden_with_every_page_added() {
        // A twin no other test asks for, so it is not loaded yet when the story is opened.
        let font = "Tinos";
        if !Harness::new().app.fonts.is_installed("Liberation Serif") {
            eprintln!("no twin of {font} is installed here");
            return;
        }
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text(&"It was nearly midnight and the Prime Minister sat alone in his office. ".repeat(1500));
        for st in &mut h.app.doc.flow.styles {
            st.font = font.into();
        }
        h.app.typing.font = font.into();
        let mut o = h.reopened("font-garden");
        // In the browser frames go by before the font's files have come: its pages are measured
        // with egui's own font meanwhile.
        o.app.themes.theme = theme::Theme::City;
        o.app.eggs.odds = Some(0.0);
        o.app.grow_garden();
        o.frames(200, vec![], Modifiers::NONE);
        let floors = |h: &Harness| h.app.eggs.houses.iter().map(|h| h.1).sum::<usize>();
        let pages = o.app.doc.pages();
        assert_eq!(o.app.doc.garden, [pages as u32], "measured with its own font, not with the one standing in for it");
        assert_eq!(floors(&o), pages);
        while o.app.doc.pages() == pages {
            o.type_text(&" It was nearly midnight and the Prime Minister sat alone in his office.".repeat(5));
        }
        o.frames(200, vec![], Modifiers::NONE);
        assert_eq!(floors(&o), pages + 1, "a page added is a floor more");
    }

    #[test]
    fn dropping_the_changes_since_saving_keeps_the_garden_grown_since() {
        let dir = test_dir("garden-drop");
        let mut h = Harness::new();
        in_the_garden(&mut h, 0.0);
        h.type_text("A beginning.");
        h.app.save_to(dir.join("story.caprice"));
        let small = first_plant(&mut h);
        h.type_text(&" It was nearly midnight and the Prime Minister sat alone in his office.".repeat(220));
        let grown = first_plant(&mut h);
        let kept = h.app.doc.garden.clone();
        assert!(grown > small * 2.0);
        let ctx = h.ctx.clone();
        h.app.drop_changes(&ctx);
        assert_eq!(h.app.doc.pages(), 1, "the text is as saved");
        assert_eq!(first_plant(&mut h), grown, "the garden is not");
        assert_eq!(h.app.doc.garden, kept, "and it is kept so, for the next time it is saved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_story_begun_is_not_unsaved_for_its_garden() {
        let mut h = Harness::new();
        in_the_garden(&mut h, 0.0);
        assert_eq!(h.app.doc.garden, [1]);
        assert!(!h.app.unsaved());
    }

    /// A shelf in a folder of its own, as the browser has: saving and opening ask there.
    fn with_shelf(h: &mut Harness, name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("caprice-shelf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        h.app.shelf.dir = Some(dir.clone());
        dir
    }

    #[test]
    fn in_the_browser_open_another_on_the_welcome_page_shows_the_stories_kept_here() {
        let mut there = Harness::new();
        let dir = with_shelf(&mut there, "welcome-open");
        there.frames(3, vec![], Modifiers::NONE);
        there.type_text("Kept in this browser.");
        there.save_on_shelf();

        let mut h = started_without_a_file(&dir.join("start"));
        h.app.shelf.dir = Some(dir.clone());
        h.click_widget("Open another\u{2026}");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.labels().contains("Kept in this browser"), "the shelf shows its stories: {}", h.labels());
        h.click_widget("Kept in this browser");
        h.frames((start::FLIGHT * 60.0) as usize + 2, vec![], Modifiers::NONE);
        assert!(!h.app.start.open, "the welcome gives way to the story");
        assert_eq!(h.text(), "Kept in this browser.");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_saving_asks_for_a_name_and_the_story_is_kept_under_it() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "save");
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("It was a dark night.");
        h.key(Key::S, Modifiers::COMMAND);
        assert!(h.labels().contains("Stories are kept in this browser"), "a name is asked for, not a place");
        assert!(h.app.path.is_none() && h.app.unsaved(), "not saved yet");
        // The name offered is the story's first words; typing goes to it, not to the page.
        h.type_text(" again");
        h.key(Key::Enter, Modifiers::NONE);
        let path = dir.join("It was a dark night again.caprice");
        assert_eq!(h.app.path.as_deref(), Some(path.as_path()), "saved under the name");
        assert!(std::fs::read_to_string(&path).unwrap().contains("It was a dark night."));
        assert_eq!(h.text(), "It was a dark night.", "the page took none of the name");
        assert!(!h.app.unsaved() && !h.labels().contains("Stories are kept in this browser"), "and the question is gone");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_opening_lists_the_stories_kept_and_opens_the_one_chosen() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "open");
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("The sea was calm.");
        h.key(Key::S, Modifiers::COMMAND);
        h.key(Key::Enter, Modifiers::NONE);

        let mut again = Harness::new();
        again.app.shelf.dir = Some(dir.clone());
        again.frames(3, vec![], Modifiers::NONE);
        again.key(Key::O, Modifiers::COMMAND);
        assert!(again.labels().contains("The sea was calm"), "the story is on the list");
        again.click_widget("The sea was calm");
        again.frames(3, vec![], Modifiers::NONE);
        assert_eq!(again.text(), "The sea was calm.");
        assert_eq!(again.app.path.as_deref(), Some(dir.join("The sea was calm.caprice").as_path()), "and saves back there");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_escape_saves_nothing() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "cancel");
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Draft");
        h.key(Key::S, Modifiers::COMMAND);
        h.key(Key::Escape, Modifiers::NONE);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.app.path.is_none() && h.app.dialog.is_none() && !dir.exists(), "nothing saved, nothing waiting");
        assert!(!h.labels().contains("Stories are kept in this browser"));
    }

    #[test]
    fn in_the_browser_hiding_the_page_saves_the_story_and_keeps_a_version_at_once() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "hidden");
        (h.app.keep.autosave, h.app.keep.dir, h.app.keep.clock) = (true, Some(dir.join("versions")), Some(4_000_000));
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Kept on the shelf.");
        h.key(Key::S, Modifiers::COMMAND);
        h.key(Key::Enter, Modifiers::NONE);
        let path = dir.join("Kept on the shelf.caprice");
        h.type_text(" And more, just before the tab was closed.");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("And more"), "autosave has not come yet");
        let versions = || std::fs::read_dir(dir.join("versions")).map_or(0, |d| d.flat_map(|e| std::fs::read_dir(e.unwrap().path()).unwrap()).count());
        let before = versions();

        h.app.page_hidden(true);
        assert!(std::fs::read_to_string(&path).unwrap().contains("And more"), "saved as the page went");
        assert!(versions() > before, "and a version kept");
        let after = versions();
        h.app.page_hidden(true);
        assert_eq!(versions(), after, "still hidden: nothing more");
        // Shown again (each frame says so), written in, and hidden again: kept again.
        h.app.keep.clock = Some(4_000_600);
        h.type_text(" Written after coming back.");
        h.app.page_hidden(true);
        assert!(versions() > after, "hidden again, kept again");
        assert!(std::fs::read_to_string(&path).unwrap().contains("coming back"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_page_that_lost_its_drawing_loads_again_back_at_the_story_and_the_caret() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "lost-drawing");
        h.app.keep.autosave = true;
        h.app.again = again::Again::kept_in(Some(dir.join("again.json")));
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Kept on the shelf.");
        h.key(Key::S, Modifiers::COMMAND);
        h.key(Key::Enter, Modifiers::NONE);
        let path = dir.join("Kept on the shelf.caprice");
        h.type_text(" Written since.");
        for _ in 0.." since.".len() {
            h.key(Key::ArrowLeft, Modifiers::SHIFT);
        }
        let (caret, anchor) = (h.app.caret, h.app.anchor);

        platform::lose_drawing(true);
        h.frames(2, vec![], Modifiers::NONE);
        platform::lose_drawing(false);
        assert!(std::fs::read_to_string(&path).unwrap().contains("Written since."), "saved before loading again");

        // The page loaded again: a new app, which begins at the welcome in the browser.
        let mut back = Harness::new();
        back.app.shelf.dir = Some(dir.clone());
        back.app.keep.autosave = true;
        back.app.again = again::Again::kept_in(Some(dir.join("again.json")));
        back.app.start.open = true;
        back.app.again.look();
        back.frames(3, vec![], Modifiers::NONE);
        assert!(!back.app.start.open, "the story, not the welcome");
        assert_eq!(back.app.doc.visible_text(), "Kept on the shelf. Written since.");
        assert_eq!((back.app.caret, back.app.anchor), (caret, anchor), "the selection as it was");
        assert_eq!(back.app.path.as_deref(), Some(path.as_path()));
        assert_eq!(back.app.story_id, h.app.story_id);
        assert_eq!(back.app.live.device, h.app.live.device, "the same device in the story's room, which keeps its pen");
        assert!(!back.app.unsaved() && back.app.changed_since_saved(), "saved, and still changed since saving by hand");
        assert!(!dir.join("again.json").exists(), "only once: opened later, Caprice welcomes");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_never_saved_comes_back_unsaved_when_the_page_loads_again() {
        let mut h = Harness::new();
        let dir = test_dir("lost-drawing-unsaved");
        h.app.again = again::Again::kept_in(Some(dir.join("again.json")));
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Not saved anywhere.");
        // What the magic themes have grown, as if it once had more chapters and pages.
        h.app.doc.garden = vec![7, 3];
        platform::lose_drawing(true);
        h.frames(2, vec![], Modifiers::NONE);
        assert!(platform::reloaded(), "loaded again");
        platform::lose_drawing(false);

        let mut back = Harness::new();
        back.app.again = again::Again::kept_in(Some(dir.join("again.json")));
        back.app.again.look();
        back.frames(3, vec![], Modifiers::NONE);
        assert_eq!(back.app.doc.visible_text(), "Not saved anywhere.");
        assert!(back.app.path.is_none() && back.app.unsaved(), "still to be saved");
        assert_eq!(back.app.doc.garden, [7, 3], "never closed, so nothing grown comes down");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_just_saved_has_no_changes_to_lose() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "no-changes");
        h.app.keep.autosave = true;
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Saved, and nothing since.");
        h.key(Key::S, Modifiers::COMMAND);
        h.key(Key::Enter, Modifiers::NONE);
        assert!(!h.app.unsaved());
        h.wait(6.0);
        assert!(!h.app.keep.has_changes(), "the garden {:?} is no change", h.app.doc.garden);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_fresh_story_nobody_wrote_in_keeps_no_version() {
        let mut h = Harness::new();
        let dir = std::env::temp_dir().join(format!("caprice-blank-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        h.app.keep.dir = Some(dir.clone());
        h.frames(3, vec![], Modifiers::NONE);
        h.wait(6.0);
        h.wait(versions::KEEP_EVERY);
        assert!(!dir.exists(), "nothing worth keeping, its garden {:?} or not", h.app.doc.garden);
    }

    #[test]
    fn where_claude_cannot_be_asked_its_menus_and_the_pen_are_off() {
        let mut h = Harness::new();
        h.app.claude = false;
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Nobody to ask.");
        h.click_widget("Claude");
        h.click_widget("Scene");
        let shown = h.labels();
        assert!(!shown.contains("Circle text with the pen") && !shown.contains("Describe the scene"), "no menu opens");
        h.key(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(!h.app.pen, "and Ctrl+Shift+P takes up no pen");
        assert_eq!(h.text(), "Nobody to ask.");
    }

    impl Harness {
        /// File → New, as in the browser.
        fn file_new(&mut self) {
            self.click_widget("File");
            // A menu item is read with its shortcut, which New has none of.
            self.click_widget("New ");
        }
    }

    #[test]
    fn in_the_browser_new_offers_to_save_the_story_then_begins_a_blank_one() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "new-save");
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("The first story.");
        let first = h.app.story_id.clone();
        h.file_new();
        assert!(h.labels().contains("before beginning a new story"), "asked first");
        assert_eq!(h.text(), "The first story.", "nothing gone yet");
        h.click_widget("Save\u{2026}");
        h.key(Key::Enter, Modifiers::NONE);
        assert!(std::fs::read_to_string(dir.join("The first story.caprice")).unwrap().contains("The first story."), "saved");
        assert_eq!(h.text(), "", "then a blank story");
        assert!(h.app.path.is_none() && !h.app.unsaved() && h.app.story_id != first, "a new one, with nothing to save");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_new_can_leave_the_story_unsaved_and_with_nothing_to_save_asks_nothing() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "new-drop");
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Not worth keeping.");
        h.file_new();
        h.click_widget("Don\u{2019}t save");
        assert_eq!(h.text(), "", "a blank story");
        assert!(!dir.exists(), "and nothing saved");

        h.type_text("x");
        h.key(Key::Backspace, Modifiers::NONE);
        let blank = h.app.story_id.clone();
        h.file_new();
        assert!(h.app.leaving.is_none(), "nothing to save, nothing asked");
        assert!(h.app.story_id != blank && h.text().is_empty(), "a new blank story at once");
    }

    /// The browser's shelf and Caprice's server, a stand-in for it: `cloud.json` beside the
    /// stories, a clock the test moves, and (when `signed_in`) back from signing in as Ada.
    fn online(h: &mut Harness, dir: &std::path::Path, signed_in: bool) -> std::rc::Rc<cloud::stand_in::StandIn> {
        let server = std::rc::Rc::new(cloud::stand_in::StandIn::default());
        server.0.borrow_mut().providers = vec!["google".into()];
        if signed_in {
            server.0.borrow_mut().signed_in = Some(("Ada".into(), "ada".into()));
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("cloud.json"), r#"{"signing_in":true}"#).unwrap();
        }
        h.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        h.app.cloud.clock = Some(1000.0);
        server
    }

    impl Harness {
        /// Time goes by for the stories online, and the app runs some frames meanwhile.
        fn later(&mut self, secs: f64) {
            self.app.cloud.clock = self.app.cloud.clock.map(|t| t + secs);
            self.frames(12, vec![], Modifiers::NONE);
        }

        /// Save a new story on the shelf under the name it suggests.
        fn save_on_shelf(&mut self) {
            self.key(Key::S, Modifiers::COMMAND);
            self.key(Key::Enter, Modifiers::NONE);
        }
    }

    /// What is online, as (name, file) for each story.
    fn stories_online(server: &cloud::stand_in::StandIn) -> Vec<(String, String)> {
        server.0.borrow().stories.values().map(|(name, _, bytes)| (name.clone(), String::from_utf8_lossy(bytes).into_owned())).collect()
    }

    #[test]
    fn in_the_browser_nothing_is_asked_of_the_server_until_the_writer_signs_in() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-quiet");
        let server = online(&mut h, &dir, false);
        h.app.keep.autosave = true;
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("It was a dark night.");
        h.save_on_shelf();
        h.later(cloud::LOOK_EVERY + 1.0);
        assert!(server.0.borrow().asked.is_empty(), "signed out, nothing is sent: {:?}", server.0.borrow().asked);

        h.click_widget("File");
        h.click_widget("Stories online\u{2026} ");
        assert!(h.labels().contains("Sign in with Google"), "the sign-ins the server has are offered");
        h.type_text(" Unsaved words.");
        h.click_widget("Sign in with Google");
        assert_eq!(server.0.borrow().went_to, ["/api/login/google"], "the page goes to Google's sign-in");
        assert!(!h.app.unsaved(), "the story was saved before the page went");

        // Back from Google: the page starts again, and finds Ada signed in.
        server.0.borrow_mut().signed_in = Some(("Ada".into(), "ada".into()));
        let mut back = Harness::new();
        back.app.shelf.dir = Some(dir.clone());
        back.app.keep.autosave = true;
        back.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        back.app.cloud.clock = Some(2000.0);
        back.frames(12, vec![], Modifiers::NONE);
        assert_eq!(back.app.cloud.who.as_ref().map(|w| w.name.as_str()), Some("Ada"));
        let online = stories_online(&server);
        assert_eq!(online.len(), 1, "the story on the shelf went up");
        assert_eq!(online[0].0, "It was a dark night");
        assert!(online[0].1.contains("It was a dark night. Unsaved words."), "as saved");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_browser_that_forgets_its_files_still_finds_the_writer_signed_in() {
        let dir = test_dir("online-forgetful");
        let server = std::rc::Rc::new(cloud::stand_in::StandIn::default());
        server.0.borrow_mut().providers = vec!["google".into()];
        // Ladybird keeps IndexedDB only in memory: back from Google, and after it is closed, the
        // shelf is empty and `cloud.json` gone. The server's note in a cookie is still there.
        let start = |server: &std::rc::Rc<cloud::stand_in::StandIn>| {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut h = started_without_a_file(&dir);
            h.app.shelf.dir = Some(dir.clone());
            h.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
            h.app.cloud.clock = Some(1000.0);
            h.frames(12, vec![], Modifiers::NONE);
            h
        };
        server.0.borrow_mut().signed_in = Some(("Ada Lovelace".into(), "ada".into()));
        server.0.borrow_mut().noted = true;
        for _ in 0..2 {
            let h = start(&server);
            assert_eq!(h.app.cloud.who.as_ref().map(|w| w.name.as_str()), Some("Ada Lovelace"), "signed in, as the server says");
            assert!(h.painted_texts().contains("Your stories are kept online too, as Ada Lovelace."), "{}", h.painted_texts());
        }

        // The session runs out: asked once more, the server takes its note away, and then nothing is sent.
        server.0.borrow_mut().signed_in = None;
        let mut h = start(&server);
        assert!(h.app.cloud.who.is_none());
        assert!(h.labels().contains("Sign in with Google"), "signing in is offered again");
        server.0.borrow_mut().asked.clear();
        let _h = start(&server);
        assert!(server.0.borrow().asked.is_empty(), "signed out, nothing is sent: {:?}", server.0.borrow().asked);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The Scene menu's "Describe the scene", the description typed, and Draw, then frames until
    /// the painting is over.
    fn describe_scene(h: &mut Harness, what: &str) {
        h.click_widget("Scene");
        h.click_widget("Describe the scene\u{2026}");
        h.frames(2, vec![], Modifiers::NONE);
        h.type_text(what);
        h.click_widget("Draw");
        for _ in 0..300 {
            h.frames(1, vec![], Modifiers::NONE);
            if !h.app.backdrop.drawing() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the painting never ended");
    }

    #[test]
    fn in_the_browser_a_scene_described_is_painted_by_caprice_s_server() {
        let mut h = Harness::new();
        h.app.claude = false;
        let dir = with_shelf(&mut h, "online-scene");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("The lighthouse stood alone.");
        h.click_widget("Scene");
        h.click_widget("Describe the scene\u{2026}");
        h.frames(2, vec![], Modifiers::NONE);
        assert!(h.labels().contains("goes to Claude (Anthropic)"), "the writer is told what leaves the browser first");
        h.key(Key::Escape, Modifiers::NONE);
        h.app.backdrop.panel = false;
        describe_scene(&mut h, "A lighthouse at dusk");
        assert!(server.0.borrow().asked.contains(&"POST /api/scene".to_owned()), "{:?}", server.0.borrow().asked);
        let scene = h.app.doc.scenes.iter().find(|s| !s.versions.is_empty()).expect("a scene is painted");
        assert!(scene.versions[0].contains("#a52"), "with the server's picture");
        assert!(server.0.borrow().kept.is_empty(), "come and kept, the server's copy goes");
        assert!(h.app.backdrop.asked().contains("A lighthouse at dusk"));
        h.click_widget("Scene");
        assert!(h.labels().contains("49 scenes left today"), "the menu says how many are left");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_scene_painted_is_saved_at_once_and_a_new_story_goes_on_the_shelf_with_it() {
        let mut h = Harness::new();
        h.app.claude = false;
        let dir = with_shelf(&mut h, "online-scene-kept");
        let server = online(&mut h, &dir, true);
        h.app.keep.autosave = true;
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("The lighthouse stood alone.");
        assert!(h.app.path.is_none(), "a new story, never saved");
        describe_scene(&mut h, "A lighthouse at dusk");
        let path = h.app.path.clone().expect("put on the shelf when the painting came");
        assert!(!h.app.unsaved(), "nothing left to save");
        assert!(std::fs::read_to_string(&path).unwrap().contains("#a52"), "the file holds the picture");

        // A story with a file is saved at once too, not when it would save itself.
        h.type_text(" Night fell.");
        describe_scene(&mut h, "The lamp lit");
        assert!(!h.app.unsaved(), "saved as the painting came");
        assert_eq!(std::fs::read_to_string(&path).unwrap().matches("#a52").count(), 2, "with both pictures");
        h.later(cloud::UP_AFTER + 1.0);
        let online = stories_online(&server);
        assert!(online.iter().any(|(_, file)| file.matches("#a52").count() == 2), "and online soon after");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_shown_again_from_online_keeps_its_scene_on_screen() {
        let mut h = Harness::new();
        h.app.claude = false;
        let dir = with_shelf(&mut h, "online-scene-again");
        let server = online(&mut h, &dir, true);
        h.app.keep.autosave = true;
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("The lighthouse stood alone.");
        describe_scene(&mut h, "A lighthouse at dusk");
        h.later(cloud::UP_AFTER + 1.0);
        let shown = h.scene_shown().expect("the scene behind the page");

        changed_elsewhere(&server, "The lighthouse stood alone.", "The lighthouse stood alone, and waited.");
        h.app.cloud.clock = h.app.cloud.clock.map(|t| t + cloud::LOOK_EVERY + 1.0);
        for _ in 0..30 {
            h.frames(1, vec![], Modifiers::NONE);
            if h.text().contains("waited") {
                break;
            }
        }
        assert_eq!(h.text(), "The lighthouse stood alone, and waited.", "shown as it is online");
        // Not rendered again (seconds on a phone, the page blank meanwhile): there in the same frame.
        assert_eq!(h.app.shown_scene(), Some(shown), "the scene stays behind the page");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_scene_painted_while_the_page_went_comes_back_when_the_story_opens_again() {
        let mut h = Harness::new();
        h.app.claude = false;
        let dir = with_shelf(&mut h, "online-scene-back");
        let server = online(&mut h, &dir, true);
        h.app.keep.autosave = true;
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("The lighthouse stood alone.");
        h.save_on_shelf();
        let path = h.app.path.clone().unwrap();
        // Painted, but the page went before the answer came (here: it never comes).
        server.0.borrow_mut().lose_answers = true;
        describe_scene(&mut h, "A lighthouse at dusk");
        assert!(h.app.doc.scenes.iter().all(|s| s.versions.is_empty()), "nothing came");
        assert_eq!(server.0.borrow().kept.len(), 1, "but the server kept it");

        // The page again, the story opened: the picture is back, pinned where it was asked for.
        server.0.borrow_mut().lose_answers = false;
        drop(h);
        let mut back = Harness::new();
        back.app.claude = false;
        back.app.shelf.dir = Some(dir.clone());
        back.app.keep.autosave = true;
        back.app.keep.autosave = true;
        back.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        back.app.cloud.clock = Some(2000.0);
        back.frames(6, vec![], Modifiers::NONE);
        let ctx = back.ctx.clone();
        back.app.open_path(&ctx, path.clone());
        back.frames(6, vec![], Modifiers::NONE);
        let scene = back.app.doc.scenes.iter().find(|s| !s.versions.is_empty()).expect("the scene is back");
        assert!(scene.versions[0].contains("#a52") && scene.at == 0);
        assert!(std::fs::read_to_string(&path).unwrap().contains("#a52"), "saved at once");
        assert!(server.0.borrow().kept.is_empty(), "and the server need keep it no longer");
        // Opened once more, it is not added twice.
        back.app.open_path(&ctx, path.clone());
        back.frames(6, vec![], Modifiers::NONE);
        assert_eq!(back.app.doc.scenes.iter().map(|s| s.versions.len()).sum::<usize>(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_signed_out_no_scene_is_painted_and_nothing_is_asked() {
        let mut h = Harness::new();
        h.app.claude = false;
        let dir = with_shelf(&mut h, "online-scene-out");
        let server = online(&mut h, &dir, false);
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("The lighthouse stood alone.");
        h.click_widget("Scene");
        assert!(h.labels().contains("Describe the scene"), "the Scene menu is there");
        h.click_widget("Describe the scene\u{2026}");
        assert!(!h.app.backdrop.panel, "but painting waits for signing in");
        assert!(server.0.borrow().asked.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn when_the_day_s_scenes_are_used_up_the_writer_is_told_and_nothing_is_painted() {
        let mut h = Harness::new();
        h.app.claude = false;
        let dir = with_shelf(&mut h, "online-scene-none");
        let server = online(&mut h, &dir, true);
        server.0.borrow_mut().no_painting = Some((503, "No more scenes today: Caprice paints 50 a day for everyone. More tomorrow.".into()));
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("The lighthouse stood alone.");
        describe_scene(&mut h, "A lighthouse at dusk");
        assert!(h.app.shown_status.contains("No more scenes today"), "the writer is told why: {}", h.app.shown_status);
        assert!(h.app.doc.scenes.iter().all(|s| s.versions.is_empty()), "no picture");
        h.click_widget("Scene");
        assert!(h.labels().contains("No more scenes today"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn signed_in_the_welcome_greets_the_writer_by_their_first_name() {
        let dir = test_dir("online-greeting");
        let mut h = started_without_a_file(&dir);
        h.app.shelf.dir = Some(dir.clone());
        let server = online(&mut h, &dir, false);
        h.frames(3, vec![], Modifiers::NONE);
        let hello = |h: &Harness| h.painted_texts().lines().find(|l| l.starts_with("Good ") || l.starts_with("Writing late")).map(str::to_owned);
        let before = hello(&h).expect("the greeting is shown");
        assert!(!before.contains(','), "signed out, no name: {before:?}");
        assert!(h.labels().contains("Sign in with Google"), "and signing in is offered, where it is seen first");

        // Back from Google's sign-in, the page starts again.
        server.0.borrow_mut().signed_in = Some(("Ada Lovelace".into(), "ada".into()));
        std::fs::write(dir.join("cloud.json"), r#"{"signing_in":true}"#).unwrap();
        h.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        h.app.cloud.clock = Some(1000.0);
        h.frames(12, vec![], Modifiers::NONE);
        let after = hello(&h).expect("the greeting is shown");
        assert!(after.contains(", Ada.") || after.contains(", Ada?"), "by the first name: {after:?}");
        assert!(h.painted_texts().contains("Your stories are kept online too, as Ada Lovelace."), "{}", h.painted_texts());
        assert!(!h.labels().contains("Sign in with Google"), "signed in, it is not offered again");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_welcome_s_line_on_stories_kept_online_is_readable_in_every_theme() {
        let dir = test_dir("online-readable");
        let mut h = started_without_a_file(&dir);
        h.app.shelf.dir = Some(dir.clone());
        let server = online(&mut h, &dir, false);
        server.0.borrow_mut().signed_in = Some(("Ada Lovelace".into(), "ada".into()));
        std::fs::write(dir.join("cloud.json"), r#"{"signing_in":true}"#).unwrap();
        h.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        h.app.cloud.clock = Some(1000.0);
        h.frames(12, vec![], Modifiers::NONE);
        for t in theme::Theme::ALL {
            let ctx = h.ctx.clone();
            h.app.themes.choose(&ctx, t);
            h.wait(1.0);
            let c = painted_contrast(&h, "Your stories are kept online too, as Ada Lovelace.");
            assert!(c >= 3.5, "{t:?}: {c:.1}, quiet but readable, like the page bar");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_welcome_s_google_button_goes_straight_to_google_s_sign_in() {
        let dir = test_dir("online-welcome-button");
        let mut h = started_without_a_file(&dir);
        h.app.shelf.dir = Some(dir.clone());
        let server = online(&mut h, &dir, false);
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("Sign in with Google");
        assert_eq!(server.0.borrow().went_to, ["/api/login/google"], "one click, and the page goes to Google");
        assert!(server.0.borrow().asked.is_empty(), "nothing was asked of the server on the way: {:?}", server.0.borrow().asked);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_saved_goes_online_a_little_later() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-up");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("The sea was calm.");
        h.save_on_shelf();
        h.frames(12, vec![], Modifiers::NONE);
        assert!(stories_online(&server).is_empty(), "not at once: the writer often saves again");
        h.later(cloud::UP_AFTER + 1.0);
        assert!(stories_online(&server)[0].1.contains("The sea was calm."));

        h.type_text(" Then the wind came.");
        h.key(Key::S, Modifiers::COMMAND);
        h.later(cloud::UP_AFTER + 1.0);
        let online = stories_online(&server);
        assert_eq!(online.len(), 1, "the same story, newer");
        assert!(online[0].1.contains("Then the wind came."));
        h.key(Key::O, Modifiers::COMMAND);
        assert!(h.labels().contains("online"), "the shelf says it is online");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_newer_online_comes_down_onto_the_shelf_and_opens() {
        // Written in another browser.
        let mut there = Harness::new();
        let elsewhere = with_shelf(&mut there, "online-there");
        let server = online(&mut there, &elsewhere, true);
        there.frames(12, vec![], Modifiers::NONE);
        there.type_text("Written on the train.");
        there.save_on_shelf();
        there.later(cloud::UP_AFTER + 1.0);
        assert_eq!(stories_online(&server).len(), 1);

        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-down");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cloud.json"), r#"{"signing_in":true}"#).unwrap();
        h.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        h.app.cloud.clock = Some(5000.0);
        h.frames(12, vec![], Modifiers::NONE);
        assert!(dir.join("Written on the train.caprice").exists(), "it came down onto this shelf");
        h.key(Key::O, Modifiers::COMMAND);
        h.click_widget("Written on the train");
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "Written on the train.");
        h.later(cloud::LOOK_EVERY + 1.0);
        assert_eq!(stories_online(&server).len(), 1, "and it is one story, not two");
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(elsewhere).unwrap();
    }

    /// The same story open on a laptop and a phone, both signed in to the same stand-in server:
    /// written on the laptop, brought down onto the phone's shelf and opened there.
    fn laptop_and_phone(name: &str) -> (Harness, Harness, std::rc::Rc<cloud::stand_in::StandIn>, Vec<std::path::PathBuf>) {
        let mut laptop = Harness::new();
        let here = with_shelf(&mut laptop, &format!("{name}-laptop"));
        let server = online(&mut laptop, &here, true);
        laptop.app.keep.autosave = true;
        laptop.frames(12, vec![], Modifiers::NONE);
        laptop.type_text("Once upon a time.");
        laptop.save_on_shelf();
        laptop.later(cloud::UP_AFTER + 1.0);

        let mut phone = Harness::new();
        let there = with_shelf(&mut phone, &format!("{name}-phone"));
        std::fs::create_dir_all(&there).unwrap();
        std::fs::write(there.join("cloud.json"), r#"{"signing_in":true}"#).unwrap();
        phone.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(there.join("cloud.json")));
        phone.app.cloud.clock = Some(5000.0);
        phone.app.keep.autosave = true;
        phone.frames(12, vec![], Modifiers::NONE);
        let ctx = phone.ctx.clone();
        phone.app.open_path(&ctx, there.join("Once upon a time.caprice"));
        phone.frames(3, vec![], Modifiers::NONE);
        (laptop, phone, server, vec![here, there])
    }

    /// Both devices run a few frames, one after the other, as they would side by side.
    fn side_by_side(a: &mut Harness, b: &mut Harness, frames: usize) {
        for _ in 0..frames {
            a.frames(1, vec![], Modifiers::NONE);
            b.frames(1, vec![], Modifiers::NONE);
        }
    }

    #[test]
    fn a_story_open_on_two_devices_is_written_on_one_and_followed_live_on_the_other() {
        let (mut laptop, mut phone, server, dirs) = laptop_and_phone("live-follow");
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(laptop.app.can_edit(), "the laptop came first: it holds the pen");
        assert!(!phone.app.can_edit(), "the phone follows");
        assert!(phone.labels().contains("Editing is off here"), "and says so: {}", phone.labels());

        // Typed on the laptop, it shows on the phone within a second or so.
        laptop.type_text(" The end.");
        laptop.wait(live::BATCH_EVERY + 0.1);
        side_by_side(&mut laptop, &mut phone, 3);
        assert_eq!(phone.text(), "Once upon a time. The end.");
        // The phone cannot change it: typing, pasting and undo do nothing there.
        phone.type_text("Hello");
        phone.frames(1, vec![egui::Event::Paste("pasted".into())], Modifiers::NONE);
        phone.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(phone.text(), "Once upon a time. The end.");
        // An undo on the laptop is followed too.
        laptop.key(Key::Z, Modifiers::COMMAND);
        laptop.wait(live::BATCH_EVERY + 0.1);
        side_by_side(&mut laptop, &mut phone, 3);
        assert_eq!(phone.text(), laptop.text());
        let said = server.0.borrow().rooms.borrow().values().flat_map(|r| r.said.clone()).collect::<Vec<_>>();
        assert!(!said.iter().any(|(d, kind)| *d == phone.app.live.device && kind == "edits"), "the phone sent no edits: {said:?}");
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn chapters_taken_out_on_one_device_leave_the_other_s_igloos_until_it_opens_the_story_again() {
        let (mut laptop, mut phone, _server, dirs) = laptop_and_phone("live-garden");
        for h in [&mut laptop, &mut phone] {
            let ctx = h.ctx.clone();
            h.app.themes.choose(&ctx, theme::Theme::Snow);
            h.app.eggs.odds = Some(0.0);
        }
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(laptop.app.can_edit() && !phone.app.can_edit(), "written on the laptop, followed on the phone");
        let igloos = |h: &Harness| h.app.eggs.snow.clone().unwrap().igloos.len();
        laptop.key(Key::Enter, Modifiers::NONE);
        for n in ["One", "Two", "Three"] {
            laptop.type_text(&format!("Chapter {n}"));
            laptop.pick_style("Chapter");
            laptop.key(Key::Enter, Modifiers::NONE);
            laptop.type_text(&SENTENCE.repeat(60));
            laptop.key(Key::Enter, Modifiers::NONE);
        }
        laptop.wait(live::BATCH_EVERY + 0.1);
        side_by_side(&mut laptop, &mut phone, 6);
        assert_eq!(phone.text(), laptop.text(), "followed");
        assert!(igloos(&laptop) == 3 && igloos(&phone) == 3, "an igloo a chapter on both");

        // The chapters taken out on the laptop: on the phone, following, nothing comes down.
        laptop.key(Key::A, Modifiers::COMMAND);
        laptop.key(Key::Backspace, Modifiers::NONE);
        laptop.type_text("Only this is left.");
        laptop.wait(live::BATCH_EVERY + 0.1);
        side_by_side(&mut laptop, &mut phone, 6);
        assert_eq!(phone.text(), "Only this is left.");
        assert!(igloos(&laptop) == 3 && igloos(&phone) == 3, "nothing comes down where the story is open");
        // The laptop saves and closes it: the phone keeps showing what it had.
        laptop.key(Key::S, Modifiers::COMMAND);
        let ctx = laptop.ctx.clone();
        laptop.app.close_story(&ctx);
        laptop.later(cloud::UP_AFTER + 1.0);
        for _ in 0..4 {
            side_by_side(&mut laptop, &mut phone, 3);
            phone.later(1.0);
        }
        assert_eq!(phone.text(), "Only this is left.");
        assert_eq!(igloos(&phone), 3, "closed elsewhere, still open here");

        // Opened again on the phone, it is counted as it is: one igloo, the same as anywhere.
        let ctx = phone.ctx.clone();
        let path = phone.app.path.clone().expect("on the phone's shelf");
        // Closed (as if the question about its changes had been answered).
        phone.app.leave(&ctx, fileio::Leaving::Home);
        phone.frames(3, vec![], Modifiers::NONE);
        assert!(phone.app.start.open, "back at the welcome page");
        phone.later(cloud::LOOK_EVERY + 1.0);
        phone.app.open_path(&ctx, path);
        phone.frames(3, vec![], Modifiers::NONE);
        assert_eq!(phone.text(), "Only this is left.");
        assert_eq!(igloos(&phone), 1, "opened again, as it is now: {:?}", phone.app.doc.garden);
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_change_that_is_no_edit_reaches_the_following_device_as_the_whole_story() {
        let (mut laptop, mut phone, _server, dirs) = laptop_and_phone("live-whole");
        side_by_side(&mut laptop, &mut phone, 6);
        // Page settings change outside `Doc::apply`: no edit is sent, only the story's hash.
        let ctx = laptop.ctx.clone();
        let mut setup = laptop.app.doc.setup.clone();
        setup.margin_left += 20.0;
        laptop.app.set_setup(&ctx, setup.clone());
        laptop.wait(live::BATCH_EVERY + 0.1);
        for _ in 0..4 {
            side_by_side(&mut laptop, &mut phone, 3);
            laptop.later(1.0);
        }
        assert_eq!(phone.app.doc.setup.margin_left, setup.margin_left, "the phone fetched the whole story");
        assert_eq!(phone.app.live_hash(), laptop.app.live_hash(), "and is the same story again");
        assert!(!phone.app.can_edit(), "still following");
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_following_device_changes_nothing_with_its_tools_notes_or_scratchpad() {
        let (mut laptop, mut phone, server, dirs) = laptop_and_phone("live-readonly");
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(!phone.app.can_edit());
        let story = phone.app.live_hash();
        let ctx = phone.ctx.clone();
        phone.app.select_all(&ctx);
        // The tools that change the story do nothing; finding still works.
        for tool in ["B", "Note"] {
            phone.click_widget(tool);
        }
        phone.key(Key::B, Modifiers::COMMAND);
        phone.key(Key::N, Modifiers::COMMAND | Modifiers::ALT);
        phone.key(Key::Enter, Modifiers::COMMAND);
        phone.key(Key::Backspace, Modifiers::NONE);
        phone.click_widget("Find");
        assert!(phone.app.search.open, "finding is reading");
        phone.key(Key::Escape, Modifiers::NONE);
        // The scratchpad opens, but is not written in.
        phone.click_widget("Scratchpad");
        phone.frames(2, vec![], Modifiers::NONE);
        let field = egui::Id::new("scratchpad_text");
        phone.ctx.memory_mut(|m| m.request_focus(field));
        phone.frames(1, vec![], Modifiers::NONE);
        phone.type_text("scribbled");
        assert_eq!(phone.app.live_hash(), story, "nothing of the story changed on the phone");
        assert!(phone.app.doc.notes.is_empty() && !phone.app.doc.scratchpad.contains("scribbled"));
        let said = server.0.borrow().rooms.borrow().values().flat_map(|r| r.said.clone()).collect::<Vec<_>>();
        assert!(!said.iter().any(|(d, kind)| *d == phone.app.live.device && kind == "edits"), "and nothing was sent");

        // Should something change it all the same, the writer's story replaces it at the next click.
        phone.app.doc.scratchpad = "slipped past".into();
        phone.click_widget("Find");
        for _ in 0..4 {
            side_by_side(&mut laptop, &mut phone, 3);
            laptop.later(1.0);
        }
        assert_eq!(phone.app.live_hash(), laptop.app.live_hash(), "the writer's story again");
        assert!(!phone.app.doc.scratchpad.contains("slipped past"));
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_following_device_out_of_reach_for_a_moment_stays_locked_and_follows_again() {
        let (mut laptop, mut phone, server, dirs) = laptop_and_phone("live-lost");
        side_by_side(&mut laptop, &mut phone, 6);
        // The phone's connection drops (its screen went off): it does not unlock.
        server.cut_off(&phone.app.live.device, false);
        server.0.borrow_mut().unreachable = true;
        phone.frames(3, vec![], Modifiers::NONE);
        assert!(!phone.app.can_edit(), "still locked while it cannot reach the room");
        assert!(phone.labels().contains("Connecting again"), "and says so");
        phone.type_text("Lost words");
        assert_eq!(phone.text(), "Once upon a time.", "nothing typed there");
        // Back in reach, it follows again, and the laptop's writing reaches it.
        server.0.borrow_mut().unreachable = false;
        phone.wait(6.0);
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(!phone.app.can_edit() && !phone.labels().contains("Connecting again"));
        laptop.type_text(" Later.");
        laptop.wait(live::BATCH_EVERY + 0.1);
        side_by_side(&mut laptop, &mut phone, 6);
        assert_eq!(phone.text(), "Once upon a time. Later.");
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn words_written_where_the_pen_was_lost_are_kept_as_a_backup() {
        let (mut laptop, mut phone, server, dirs) = laptop_and_phone("live-kept");
        laptop.app.keep.dir = Some(dirs[0].join("versions"));
        side_by_side(&mut laptop, &mut phone, 6);
        // The laptop drops out long enough for the pen to pass to the phone, and writes on meanwhile.
        server.0.borrow_mut().unreachable = true;
        server.cut_off(&laptop.app.live.device, true);
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(laptop.app.can_edit(), "the laptop wrote here, so it still may");
        laptop.key(Key::End, Modifiers::COMMAND);
        laptop.type_text(" Written on the train.");
        assert!(phone.app.can_edit(), "the phone has the pen");
        phone.key(Key::End, Modifiers::COMMAND);
        phone.type_text(" Written at home.");
        phone.wait(live::BATCH_EVERY + 0.1);
        // Back in reach: the laptop keeps its own words beside the story, then follows the phone.
        server.0.borrow_mut().unreachable = false;
        laptop.wait(6.0);
        for _ in 0..4 {
            side_by_side(&mut laptop, &mut phone, 3);
            phone.later(1.0);
        }
        assert!(!laptop.app.can_edit(), "the laptop follows now");
        let kept = backups(&dirs[0].join("versions"));
        assert!(kept.iter().any(|f| f.contains("Written on the train.")), "its words are kept: {}", laptop.app.shown_status);
        assert_eq!(shelf_count(&dirs[0]), 1, "as a backup, not a story beside it");
        assert!(laptop.text().contains("Written at home.") && !laptop.text().contains("train"), "and it shows the phone's story: {}", laptop.text());
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_story_closed_where_it_was_written_goes_on_on_the_other_device_with_its_last_words() {
        let (mut laptop, mut phone, _server, dirs) = laptop_and_phone("live-closed");
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(laptop.app.can_edit() && !phone.app.can_edit());
        laptop.type_text(" Then");
        side_by_side(&mut laptop, &mut phone, 3);
        assert_eq!(phone.text(), "Once upon a time. Then", "a batch went just now");
        // Typed, and the story closed within the second, before the next batch was due.
        laptop.type_text(" the end.");
        let ctx = laptop.ctx.clone();
        laptop.app.close_story(&ctx);
        // Closed (as if the question about its changes had been answered).
        laptop.app.leave(&ctx, fileio::Leaving::Home);
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(phone.app.can_edit(), "the room gives the phone the pen as the laptop leaves");
        assert_eq!(phone.text(), "Once upon a time. Then the end.", "with the words typed last");
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn transfer_here_moves_the_pen_and_the_other_device_follows_what_is_written_here() {
        let (mut laptop, mut phone, server, dirs) = laptop_and_phone("live-transfer");
        side_by_side(&mut laptop, &mut phone, 6);
        laptop.type_text(" Typed just before.");
        // Transfer here on the phone: what the laptop typed comes over first, then the pen.
        phone.click_widget("Transfer here");
        side_by_side(&mut laptop, &mut phone, 6);
        assert!(phone.app.can_edit() && !laptop.app.can_edit(), "the phone writes, the laptop follows");
        assert_eq!(phone.text(), "Once upon a time. Typed just before.", "nothing typed on the laptop is lost");
        assert!(laptop.labels().contains("Editing is off here"));

        // It writes at its own caret, where its reader was: here, the end.
        phone.key(Key::End, Modifiers::COMMAND);
        phone.type_text(" Then the phone.");
        phone.wait(live::BATCH_EVERY + 0.1);
        side_by_side(&mut laptop, &mut phone, 3);
        assert_eq!(laptop.text(), "Once upon a time. Typed just before. Then the phone.");

        // It saves itself and goes online from the phone, as one story, not two.
        phone.wait(versions::SAVE_AFTER + 1.0);
        phone.wait(versions::SAVE_AFTER + 1.0);
        phone.later(cloud::UP_AFTER + 1.0);
        laptop.later(1.0);
        let online = stories_online(&server);
        assert_eq!(online.len(), 1, "one story: {:?}", online.iter().map(|(n, _)| n).collect::<Vec<_>>());
        assert!(online[0].1.contains("Then the phone."), "with the phone's words");
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn in_a_new_browser_the_stories_from_online_are_on_the_welcome_page() {
        let mut there = Harness::new();
        let elsewhere = with_shelf(&mut there, "online-welcome-there");
        let server = online(&mut there, &elsewhere, true);
        there.frames(12, vec![], Modifiers::NONE);
        there.type_text("Written on the train.");
        there.save_on_shelf();
        there.later(cloud::UP_AFTER + 1.0);
        assert_eq!(stories_online(&server).len(), 1);

        // Signed in in a new browser: nothing opened here yet, and the welcome page shows.
        let dir = test_dir("online-welcome");
        let mut h = started_without_a_file(&dir);
        h.app.shelf.dir = Some(dir.clone());
        std::fs::write(dir.join("cloud.json"), r#"{"signing_in":true}"#).unwrap();
        h.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        h.app.cloud.clock = Some(5000.0);
        h.frames(12, vec![], Modifiers::NONE);
        assert!(h.painted_texts().contains("Written on the train"), "among the stories last opened: {}", h.painted_texts());
        assert!(!h.painted_texts().contains("Stories you open or save will be here"));
        h.click_widget("Written on the train");
        h.frames((start::FLIGHT * 60.0) as usize + 2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "Written on the train.", "and it opens from there");
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(elsewhere).unwrap();
    }

    /// Another browser changes the story online: its file, with `from` written as `to`.
    fn changed_elsewhere(server: &cloud::stand_in::StandIn, from: &str, to: &str) {
        let (key, name, bytes) = {
            let o = server.0.borrow();
            let (key, (name, _, bytes)) = o.stories.iter().next().unwrap();
            (key.clone(), name.clone(), String::from_utf8_lossy(bytes).replace(from, to))
        };
        server.put(&key, &name, bytes.as_bytes());
    }

    #[test]
    fn the_open_story_changed_in_another_browser_is_shown_as_it_is_there() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-reload");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("First words.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        changed_elsewhere(&server, "First words.", "First words, and more from the train.");
        h.later(cloud::LOOK_EVERY + 1.0);
        assert_eq!(h.text(), "First words, and more from the train.", "the open story shows it");
        assert!(!h.app.unsaved(), "as saved");
        assert_eq!(std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "caprice")).count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The files kept among the backups (R33), in the versions folder `versions`, oldest first.
    fn backups(versions: &std::path::Path) -> Vec<String> {
        let mut found = Vec::new();
        for story in std::fs::read_dir(versions).into_iter().flatten().flatten() {
            let mut files: Vec<_> = std::fs::read_dir(story.path().join("backups")).into_iter().flatten().flatten().map(|e| e.path()).collect();
            files.sort();
            found.extend(files.iter().filter_map(|f| std::fs::read_to_string(f).ok()));
        }
        found
    }

    /// The stories on the shelf in `dir`.
    fn shelf_count(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "caprice")).count()
    }

    #[test]
    fn a_story_changed_here_and_in_another_browser_is_kept_once_as_the_newer_and_the_other_is_a_backup() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-both");
        let server = online(&mut h, &dir, true);
        let versions = dir.join("versions");
        h.app.keep.dir = Some(versions.clone());
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("First words.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);

        // Changed in another browser, then later here: what was written here is the story.
        server.0.borrow_mut().clock = 1022.0;
        changed_elsewhere(&server, "First words.", "First words, and more from the train.");
        h.later(5.0);
        h.type_text(" Written here.");
        h.key(Key::S, Modifiers::COMMAND);
        h.later(cloud::UP_AFTER + 1.0);
        h.later(1.0);
        assert_eq!(h.text(), "First words. Written here.", "the newer is kept");
        assert_eq!(shelf_count(&dir), 1, "one story, no copy beside it");
        let online = stories_online(&server);
        assert_eq!(online.len(), 1, "and one online");
        assert!(online[0].1.contains("Written here."), "the same as here");
        assert!(backups(&versions).iter().any(|b| b.contains("more from the train")), "the other browser's words are a backup");
        assert!(h.app.shown_status.contains("the other is a backup in Versions"), "{}", h.app.shown_status);
        assert_eq!(h.app.cloud.mark(&dir.join("First words.caprice")).map(|m| m.0), Some(cloud::Mark::Online));

        // Saved here, then changed later in another browser before this one looked: that is the story.
        h.type_text(" Then here.");
        h.key(Key::S, Modifiers::COMMAND);
        let saved = h.app.cloud.now();
        server.0.borrow_mut().clock = saved + 5.0;
        changed_elsewhere(&server, "Written here.", "Written here, then on the train.");
        h.later(cloud::UP_AFTER + 1.0);
        h.later(1.0);
        assert_eq!(h.text(), "First words. Written here, then on the train.", "the newer is shown");
        assert!(!h.app.unsaved());
        assert_eq!(shelf_count(&dir), 1);
        assert_eq!(stories_online(&server).len(), 1);
        assert!(backups(&versions).iter().any(|b| b.contains("Then here.")), "the words from here are a backup");

        // The backups are out of the way in the Versions window, behind "⋯", to go back to.
        h.app.open_versions();
        h.frames(3, vec![], Modifiers::NONE);
        assert!(!h.labels().contains("Backup, "), "not listed at first");
        h.click_widget("\u{22ef}");
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.labels().lines().filter(|l| l.starts_with("Backup, ")).count(), 2, "{}", h.labels());
        assert!(h.labels().contains("kept for 7 days"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_opened_with_a_newer_copy_online_is_brought_up_to_date_before_it_can_be_written_in() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-opened-old");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("First words.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        changed_elsewhere(&server, "First words.", "First words, and more from the train.");
        drop(h);

        // The page opens again, and the story with it, before it has looked online.
        let mut back = started_without_a_file(&dir);
        back.app.shelf.dir = Some(dir.clone());
        back.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        back.app.cloud.clock = Some(2000.0);
        server.0.borrow_mut().slow = true;
        let ctx = back.ctx.clone();
        back.app.open_path(&ctx, dir.join("First words.caprice"));
        back.frames(3, vec![], Modifiers::NONE);
        assert_eq!(back.text(), "First words.");
        assert!(!back.app.can_edit(), "it cannot be written in yet");
        assert!(back.labels().contains("Looking for a newer copy online"), "and says why: {}", back.labels());
        back.type_text(" Old.");
        server.answer_held();
        back.frames(12, vec![], Modifiers::NONE);
        assert_eq!(back.text(), "First words, and more from the train.", "the newer copy came first");
        assert!(back.app.can_edit() && !back.labels().contains("Looking for a newer copy"));
        back.key(Key::End, Modifiers::COMMAND);
        back.type_text(" Here.");
        assert_eq!(back.text(), "First words, and more from the train. Here.");

        // With no newer copy, or none to be had, it waits no longer than `CHECK_FOR`.
        server.0.borrow_mut().refuse = Some((500, 0, "Broken".into()));
        back.key(Key::S, Modifiers::COMMAND);
        let ctx = back.ctx.clone();
        back.app.open_path(&ctx, dir.join("First words.caprice"));
        back.frames(1, vec![], Modifiers::NONE);
        back.app.cloud.clock = back.app.cloud.clock.map(|t| t + cloud::CHECK_FOR);
        back.frames(2, vec![], Modifiers::NONE);
        assert!(back.app.can_edit());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_copy_an_older_caprice_kept_beside_a_story_becomes_a_backup_of_it() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-fold");
        let server = online(&mut h, &dir, true);
        let versions = dir.join("versions");
        h.app.keep.dir = Some(versions.clone());
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("First words.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        // Another browser, not yet with this Caprice, kept its words as a story of their own.
        let name = "First words (from another browser)";
        let copy = std::fs::read_to_string(dir.join("First words.caprice")).unwrap().replace("First words.", "Other words.");
        let copy = copy.replacen("\"id\":", "\"id\":\"0000000000000abc\",\"was\":", 1);
        server.put(&cloud::key("0000000000000abc", name), name, copy.as_bytes());
        for _ in 0..3 {
            h.later(cloud::LOOK_EVERY + 1.0);
        }
        assert_eq!(shelf_count(&dir), 1, "one story on the shelf");
        let online = stories_online(&server);
        assert_eq!(online.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["First words"], "and online");
        assert!(backups(&versions).iter().any(|b| b.contains("Other words.")), "the copy's words are a backup of the story");
        assert!(!h.app.start.listed(None).iter().any(|l| l.path.to_string_lossy().contains("another browser")), "nor among the stories last opened");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_that_differs_in_another_browser_only_in_what_each_keeps_for_itself_is_kept_once() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-own-parts");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("First words.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        // Online and here, the same words; each file holds what its browser kept for itself (the
        // garden older files held), different in each.
        let path = dir.join("First words.caprice");
        let own = |json: &str, garden: &str| json.replacen('{', &format!("{{\"garden\":{garden},"), 1);
        let here = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, own(&here, "[1]")).unwrap();
        let (key, name, there) = {
            let o = server.0.borrow();
            let (key, (name, _, bytes)) = o.stories.iter().next().unwrap();
            (key.clone(), name.clone(), String::from_utf8_lossy(bytes).into_owned())
        };
        server.put(&key, &name, own(&there, "[4, 4]").as_bytes());
        for _ in 0..3 {
            h.later(cloud::LOOK_EVERY + 1.0);
        }
        let stories = std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "caprice")).count();
        assert_eq!(stories, 1, "not kept twice");
        assert_eq!(stories_online(&server).len(), 1, "and one story online");
        assert_eq!(h.text(), "First words.");
        assert_eq!(h.app.cloud.mark(&path).map(|m| m.0), Some(cloud::Mark::Online), "but online as it is");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_saved_online_whose_answer_was_lost_is_not_kept_twice() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-lost-answer");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("First words.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        // Saved and going up as the phone puts the page away: the server has it, the page never hears.
        h.type_text(" Written on the phone.");
        h.key(Key::S, Modifiers::COMMAND);
        server.0.borrow_mut().lose_saves = true;
        h.later(cloud::UP_AFTER + 1.0);
        server.0.borrow_mut().lose_saves = false;
        assert!(stories_online(&server)[0].1.contains("Written on the phone."), "it went up");
        // Back on the page, written on before it looks again.
        h.type_text(" And on.");
        h.key(Key::S, Modifiers::COMMAND);
        h.later(cloud::LOOK_EVERY + 1.0);
        h.later(cloud::UP_AFTER + 1.0);
        h.later(cloud::LOOK_EVERY + 1.0);
        let stories = std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "caprice")).count();
        assert_eq!(stories, 1, "its own words are no other browser's");
        assert_eq!(stories_online(&server).len(), 1);
        assert!(stories_online(&server)[0].1.contains("And on."), "what was written since goes up over them");
        assert_eq!(h.app.cloud.mark(&dir.join("First words.caprice")).map(|m| m.0), Some(cloud::Mark::Online));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn words_typed_and_not_yet_saved_are_never_written_over_by_a_story_from_online() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-unsaved");
        let server = online(&mut h, &dir, true);
        let versions = dir.join("versions");
        h.app.keep.dir = Some(versions.clone());
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("First words.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        changed_elsewhere(&server, "First words.", "First words, and more from the train.");
        h.type_text(" Not saved yet.");
        h.later(cloud::LOOK_EVERY + 1.0);
        assert_eq!(h.text(), "First words. Not saved yet.", "the page keeps what was typed: it is the newest");
        assert!(backups(&versions).iter().any(|b| b.contains("more from the train")), "the words from online are a backup");
        h.later(1.0);
        assert_eq!(shelf_count(&dir), 1);
        assert!(stories_online(&server)[0].1.contains("Not saved yet."), "and what was typed went up");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn with_no_connection_the_writer_stays_signed_in_writes_on_and_is_told_backup_is_off() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-offline");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        assert_eq!(h.app.cloud.who.as_ref().map(|w| w.name.as_str()), Some("Ada"));

        // The page opens again with no network.
        server.0.borrow_mut().offline = true;
        let mut back = started_without_a_file(&dir);
        back.app.shelf.dir = Some(dir.clone());
        back.app.keep.autosave = true;
        back.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        back.app.cloud.clock = Some(2000.0);
        back.frames(12, vec![], Modifiers::NONE);
        assert_eq!(back.app.cloud.who.as_ref().map(|w| w.name.as_str()), Some("Ada"), "still signed in, by name");
        assert_eq!(back.app.shown_status, "- online backup is off for now: stories are kept in this browser only");
        let welcome = back.labels();
        assert!(welcome.contains("Online backup is off for now, Ada: your stories are kept in this browser only."), "{welcome}");
        let asked = server.0.borrow().asked.len();
        back.frames(30, vec![], Modifiers::NONE);
        assert_eq!(server.0.borrow().asked.len(), asked, "not asked again in every frame");

        // A new story is begun, written and saved, in this browser.
        back.click_widget("Blank page");
        back.frames(60, vec![], Modifiers::NONE);
        back.type_text("Written on a train.");
        back.save_on_shelf();
        back.later(cloud::UP_AFTER + 1.0);
        back.app.cloud.open = true;
        let window = back.labels();
        for said in ["Signed in with Google as Ada.", "Online backup is off for now.", "There is no connection to Caprice's server.", cloud::BACKUP_OFF] {
            assert!(window.contains(said), "{said:?} in {window}");
        }
        assert!(stories_online(&server).is_empty());

        // The network back, it goes up by itself.
        server.0.borrow_mut().offline = false;
        back.later(cloud::AGAIN_AFTER + 1.0);
        back.later(cloud::UP_AFTER + 1.0);
        assert!(stories_online(&server).iter().any(|s| s.1.contains("Written on a train.")), "{:?}", stories_online(&server));
        assert!(!back.labels().contains("Online backup is off"));
        assert_eq!(back.app.shown_status, "- online backup is on again");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn each_story_on_the_welcome_page_says_whether_it_is_online_or_only_in_this_browser() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-marks");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("Kept online.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        let up = dir.join("Kept online.caprice");
        assert_eq!(h.app.cloud.mark(&up).map(|m| m.0), Some(cloud::Mark::Online));

        // No network: the next story is saved in this browser only, and marked so.
        server.0.borrow_mut().offline = true;
        h.file_new();
        h.type_text("Written offline.");
        h.save_on_shelf();
        let here = dir.join("Written offline.caprice");
        assert_eq!(h.app.cloud.mark(&here).map(|m| m.0), Some(cloud::Mark::Waiting), "until it has tried, it is on its way");
        h.later(cloud::UP_AFTER + 1.0);
        let (mark, said) = h.app.cloud.mark(&here).unwrap();
        assert_eq!(mark, cloud::Mark::HereOnly);
        assert!(said.contains("Only in this browser for now. There is no connection") && said.contains("goes online by itself"), "{said}");
        assert_eq!(h.app.cloud.mark(&up).map(|m| m.0), Some(cloud::Mark::Online), "the one online stays marked online");

        let mut back = started_without_a_file(&dir);
        back.app.shelf.dir = Some(dir.clone());
        back.app.keep.autosave = true;
        back.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        back.app.cloud.clock = Some(2000.0);
        back.app.start.stories = None;
        back.frames(12, vec![], Modifiers::NONE);
        let welcome = back.labels();
        assert!(welcome.contains("Kept online") && welcome.contains("Written offline"), "{welcome}");
        assert!(welcome.lines().any(|l| l == "online") && welcome.lines().any(|l| l == "only in this browser"), "{welcome}");

        // The network back, the writer need not wait: Try again now sends it.
        server.0.borrow_mut().offline = false;
        back.app.cloud.open = true;
        back.frames(3, vec![], Modifiers::NONE);
        let asked = server.0.borrow().asked.len();
        back.click_widget("Try again now");
        back.frames(30, vec![], Modifiers::NONE);
        assert!(stories_online(&server).iter().any(|s| s.1.contains("Written offline.")), "{:?}", &server.0.borrow().asked[asked..]);
        back.app.cloud.open = false;
        let welcome = back.labels();
        assert!(!welcome.lines().any(|l| l == "only in this browser"), "{welcome}");
        assert_eq!(back.app.cloud.mark(&here).map(|m| m.0), Some(cloud::Mark::Online));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn another_story_saved_under_a_name_kept_already_goes_beside_it_and_replaces_nothing() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "same-name");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("The hatch lay wide open.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        // Another story, whose first words give it the same name.
        h.file_new();
        h.type_text("The hatch lay wide open. Another story.");
        h.key(Key::S, Modifiers::COMMAND);
        assert!(h.labels().contains("this one is saved beside it as \u{201c}The hatch lay wide open 2\u{201d}"), "the writer is told before saving");
        h.key(Key::Enter, Modifiers::NONE);
        let first = std::fs::read_to_string(dir.join("The hatch lay wide open.caprice")).unwrap();
        let second = std::fs::read_to_string(dir.join("The hatch lay wide open 2.caprice")).unwrap();
        assert!(!first.contains("Another story."), "the first story is as it was");
        assert!(second.contains("Another story."));
        h.later(cloud::UP_AFTER + 1.0);
        let online = stories_online(&server);
        assert_eq!(online.len(), 2, "both are online: {:?}", online.iter().map(|s| &s.0).collect::<Vec<_>>());
        assert!(online.iter().any(|s| !s.1.contains("Another story.")), "the first is not replaced online");

        // Its own file is saved over, as ever.
        h.type_text(" More.");
        h.key(Key::S, Modifiers::COMMAND);
        assert!(std::fs::read_to_string(dir.join("The hatch lay wide open 2.caprice")).unwrap().contains("More."));
        assert!(!dir.join("The hatch lay wide open 3.caprice").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_limit_pauses_stories_online_and_they_go_up_once_it_lifts() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-limit");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        server.0.borrow_mut().refuse = Some((503, 3600, "Stories online are paused until tomorrow.".into()));
        h.type_text("Written on a busy day.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        h.app.cloud.open = true;
        let labels = h.labels();
        assert!(labels.contains("Online backup is off for now.") && labels.contains("Stories online are paused until tomorrow."), "{labels}");
        server.0.borrow_mut().refuse = None;
        let asked = server.0.borrow().asked.len();
        h.later(600.0);
        assert_eq!(server.0.borrow().asked.len(), asked, "nothing is sent before the server said");
        h.later(3001.0);
        assert!(stories_online(&server)[0].1.contains("Written on a busy day."), "then it goes up");
        assert!(!h.labels().contains("Online backup is off"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn signing_out_keeps_the_stories_in_this_browser_and_sends_nothing_more() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-out");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("Mine.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        h.app.cloud.open = true;
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("Sign out");
        h.frames(6, vec![], Modifiers::NONE);
        assert!(h.app.cloud.who.is_none() && server.0.borrow().signed_in.is_none());
        assert!(dir.join("Mine.caprice").exists(), "the story stays here");
        let asked = server.0.borrow().asked.len();
        h.type_text(" More.");
        h.key(Key::S, Modifiers::COMMAND);
        h.later(cloud::LOOK_EVERY + 1.0);
        assert_eq!(server.0.borrow().asked.len(), asked, "signed out, nothing more is sent");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deleting_the_stories_online_signs_out_and_leaves_them_here() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "online-delete");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("Mine alone.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        assert_eq!(stories_online(&server).len(), 1);
        h.app.cloud.open = true;
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("Delete my stories online\u{2026}");
        h.click_widget("Delete them online");
        h.frames(6, vec![], Modifiers::NONE);
        assert!(stories_online(&server).is_empty(), "gone online");
        assert!(h.app.cloud.who.is_none(), "and signed out, so they are not put back");
        assert!(h.labels().contains("Your stories online are deleted"), "the writer is told");
        assert!(dir.join("Mine alone.caprice").exists(), "still here");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_back_and_close_story_go_back_to_the_welcome_page() {
        let dir = test_dir("back-home");
        let mut h = started_without_a_file(&dir);
        h.app.shelf.dir = Some(dir.join("shelf"));
        h.click_widget("Blank page");
        h.frames((start::FLIGHT * 60.0) as usize + 2, vec![], Modifiers::NONE);
        h.type_text("Back to the start.");
        h.save_on_shelf();

        // Saved: back goes straight to the welcome page, which offers the story to open again.
        platform::press_back();
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.app.start.open, "the welcome page shows");
        assert!(h.app.path.is_none() && h.text().is_empty(), "the story is put away");
        assert!(h.painted_texts().contains("Back to the start"), "and is among the stories: {}", h.painted_texts());
        h.click_widget("Back to the start");
        h.frames((start::FLIGHT * 60.0) as usize + 2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "Back to the start.");

        // With changes not saved, it asks first; going on writing stays.
        h.type_text(" More.");
        platform::press_back();
        h.frames(3, vec![], Modifiers::NONE);
        assert_eq!(h.app.leaving, Some(fileio::Leaving::Home), "it asks");
        assert!(h.labels().contains("before going back to your stories"), "{}", h.labels());
        h.click_widget("Cancel");
        assert!(!h.app.start.open && h.text().contains("More."), "still writing");

        // The File menu closes it too, and saving on the way keeps the words.
        h.click_widget("File");
        h.click_widget("Close story ");
        h.click_widget("Save");
        h.frames(3, vec![], Modifiers::NONE);
        assert!(h.app.start.open);
        let kept = std::fs::read_to_string(dir.join("shelf").join("Back to the start.caprice")).unwrap();
        assert!(kept.contains(" More.Back to the start."), "saved before it closed");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_the_welcome_page_shows_every_story_kept_here_after_the_ones_last_opened() {
        let dir = test_dir("welcome-all");
        let shelf = dir.join("shelf");
        let mut there = Harness::new();
        there.app.shelf.dir = Some(shelf.clone());
        there.frames(3, vec![], Modifiers::NONE);
        there.type_text("Opened long ago.");
        there.save_on_shelf();

        // Its list knows nothing of that story: it was saved by another run, and pushed out since.
        let mut h = started_without_a_file(&dir);
        h.app.shelf.dir = Some(shelf.clone());
        h.app.start.stories = None;
        h.frames(2, vec![], Modifiers::NONE);
        let shown = h.painted_texts();
        assert!(shown.contains("YOUR STORIES"), "{shown}");
        assert!(shown.contains("Opened long ago"), "every story kept here is on the page: {shown}");
        assert!(!shown.contains("Opened just now"), "not said to be opened lately: {shown}");
        h.click_widget("Opened long ago");
        h.frames((start::FLIGHT * 60.0) as usize + 2, vec![], Modifiers::NONE);
        assert_eq!(h.text(), "Opened long ago.", "and it opens from there");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_deleted_on_the_welcome_page_goes_here_online_and_on_the_writer_s_other_devices() {
        let mut there = Harness::new();
        let elsewhere = with_shelf(&mut there, "delete-there");
        let server = online(&mut there, &elsewhere, true);
        there.frames(12, vec![], Modifiers::NONE);
        there.type_text("Not worth keeping.");
        there.save_on_shelf();
        there.later(cloud::UP_AFTER + 1.0);
        // Put away there: a story open waits until it is closed.
        there.click_widget("File");
        there.click_widget("Close story ");
        assert!(there.app.start.open);

        let dir = test_dir("delete-here");
        let mut h = started_without_a_file(&dir);
        h.app.shelf.dir = Some(dir.join("shelf"));
        (h.app.keep.dir, h.app.keep.clock) = (Some(dir.join("versions")), Some(5_000_000));
        std::fs::write(dir.join("cloud.json"), r#"{"signing_in":true}"#).unwrap();
        h.app.cloud = cloud::Cloud::with(Some(server.clone()), Some(dir.join("cloud.json")));
        h.app.cloud.clock = Some(5000.0);
        h.frames(12, vec![], Modifiers::NONE);
        assert!(h.painted_texts().contains("Not worth keeping"), "come down from online");

        h.click_widget("Delete\u{2026}");
        assert!(h.painted_texts().contains("Delete it here and online, on every device?"), "it asks first");
        h.click_widget("Keep");
        assert!(dir.join("shelf").join("Not worth keeping.caprice").exists(), "kept");
        h.click_widget("Delete\u{2026}");
        h.click_widget("Delete");
        assert!(!dir.join("shelf").join("Not worth keeping.caprice").exists(), "gone from this browser");
        assert!(!h.painted_texts().contains("Not worth keeping"), "and from the welcome page");
        h.later(1.0);
        assert!(stories_online(&server).is_empty(), "and online");
        let versions = std::fs::read_dir(dir.join("versions")).unwrap().count();
        assert_eq!(versions, 1, "it stays among the versions, to bring back");
        h.later(cloud::LOOK_EVERY + 1.0);
        assert!(!dir.join("shelf").join("Not worth keeping.caprice").exists(), "and does not come back");

        there.later(cloud::LOOK_EVERY + 1.0);
        assert!(!elsewhere.join("Not worth keeping.caprice").exists(), "the other device deletes it too");
        assert!(stories_online(&server).is_empty(), "rather than put it back");
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(elsewhere).unwrap();
    }

    #[test]
    fn a_story_deleted_on_another_device_and_written_in_here_meanwhile_is_kept() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "delete-kept");
        let server = online(&mut h, &dir, true);
        h.frames(12, vec![], Modifiers::NONE);
        h.type_text("Still writing this.");
        h.save_on_shelf();
        h.later(cloud::UP_AFTER + 1.0);
        let key = server.0.borrow().stories.keys().next().unwrap().clone();
        server.delete(&key);
        h.type_text(" And more.");
        h.key(Key::S, Modifiers::COMMAND);
        h.later(cloud::UP_AFTER + 1.0);
        assert!(dir.join("Still writing this.caprice").exists(), "kept here");
        let online = stories_online(&server);
        assert!(online.len() == 1 && online[0].1.contains("And more."), "and online again: {online:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_the_browser_open_a_story_offers_to_delete_every_story_but_the_open_one() {
        let mut h = Harness::new();
        let dir = with_shelf(&mut h, "shelf-delete");
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("The first.");
        h.save_on_shelf();
        h.file_new();
        h.type_text("The second.");
        h.save_on_shelf();
        h.key(Key::O, Modifiers::COMMAND);
        h.frames(2, vec![], Modifiers::NONE);
        assert_eq!(h.labels().matches("Delete\u{2026}").count(), 1, "the open story is not offered: {}", h.labels());
        h.click_widget("Delete\u{2026}");
        h.click_widget("Delete");
        assert!(!dir.join("The first.caprice").exists() && dir.join("The second.caprice").exists());
        assert!(!h.labels().contains("The first"), "gone from the list");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn on_the_desktop_the_file_menu_has_no_new() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.click_widget("File");
        let shown = h.labels();
        assert!(shown.lines().any(|l| l.starts_with("Open")), "the menu is open");
        assert!(!shown.lines().any(|l| l.trim() == "New"), "a new story begins from the welcome there");
    }

    #[test]
    fn a_story_opened_as_its_newest_version_holds_keeps_no_copy_and_has_no_changes() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("opened-kept");
        h.type_text("As it was kept");
        h.wait(6.0);
        assert!(h.app.keep.has_changes(), "the changes are seen");
        (h.app.keep.dir, h.app.keep.clock) = (Some(dir.clone()), Some(4_000_000));
        // Its newest version, written before, holds just what the story holds now.
        let mine = dir.join(&h.app.story_id);
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("3000000.caprice"), serde_json::to_string(&h.app.doc_file()).unwrap()).unwrap();
        let id = h.app.story_id.clone();
        h.app.keep.opened(&id);
        assert!(!h.app.keep.has_changes(), "opened, nothing has changed yet");
        h.app.keep_now();
        assert_eq!(versions::times_kept(&mine), [3_000_000], "no second copy of the same");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn autosave_waits_the_whole_delay_after_a_change() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.keep.autosave = true;
        let dir = test_dir("autosave-delay");
        let path = dir.join("story.caprice");
        h.type_text("Once");
        h.app.save_to(path.clone());
        // The clock is well on before the change, so the delay must count from the change, not from the start.
        h.wait(versions::SAVE_AFTER + 1.0);
        assert!(!h.app.unsaved());
        h.type_text(" more");
        // The change is seen at the next look, and the delay counts from then.
        h.wait(6.0);
        assert!(h.app.keep.has_changes());
        h.wait(versions::SAVE_AFTER / 2.0);
        assert!(h.app.unsaved(), "half way, not yet");
        h.wait(versions::SAVE_AFTER / 2.0);
        assert!(!h.app.unsaved(), "saved once the delay is over");
        assert!(std::fs::read_to_string(&path).unwrap().contains("Once more"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn autosave_waits_while_the_leaving_question_is_asked() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.app.keep.autosave = true;
        let dir = test_dir("autosave-leaving");
        let path = dir.join("story.caprice");
        h.type_text("Once");
        h.app.save_to(path.clone());
        h.type_text(" more");
        h.app.leaving = Some(fileio::Leaving::Close);
        h.wait(6.0);
        h.wait(versions::SAVE_AFTER + 10.0);
        assert!(h.app.unsaved(), "the writer is still answering");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("more"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saving_quietly_leaves_the_status_as_it_was() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("quiet-save");
        let path = dir.join("story.caprice");
        h.type_text("Once");
        h.app.save_to(path.clone());
        h.type_text(" more");
        h.app.status = "- 2 found".into();
        h.app.save_quietly();
        assert_eq!(h.app.status, "- 2 found");
        assert!(!h.app.unsaved());
        assert!(std::fs::read_to_string(&path).unwrap().contains("Once more"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saving_quietly_still_tells_when_saving_failed() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("quiet-save-fails");
        h.type_text("Once");
        // A folder is no file to write to.
        h.app.path = Some(dir.clone());
        h.app.status = "- 2 found".into();
        h.app.save_quietly();
        assert!(h.app.status.starts_with("- save failed"), "{:?}", h.app.status);
        assert!(h.app.unsaved());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_versions_kept_in_one_second_go_to_that_second_and_the_next() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        let dir = test_dir("same-second");
        (h.app.keep.dir, h.app.keep.clock) = (Some(dir.clone()), Some(6_000_000));
        h.type_text("First");
        h.app.keep_now();
        h.type_text(", then second");
        h.app.keep_now();
        assert_eq!(versions::times_kept(&dir.join(&h.app.story_id)), [6_000_000, 6_000_001]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_story_taken_in_counts_as_the_next_version_of_the_document() {
        let mut h = Harness::new();
        h.frames(3, vec![], Modifiers::NONE);
        h.type_text("Once");
        let old = h.app.doc.version;
        assert!(old > 0, "the typing made a version");
        let (ctx, file) = (h.ctx.clone(), h.app.doc_file());
        h.app.adopt(&ctx, file);
        assert_eq!(h.app.doc.version, old + 1);
    }
}
