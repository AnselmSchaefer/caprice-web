//! The two docks: formatting on top, pages at the bottom.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Color32, FontId, Id, Rect, Sense, Stroke, UiBuilder, pos2, vec2};

use crate::{App, Appearance};
use crate::model::{
    Align, Band, BandLook, BoxLook, CM, DEFAULT_PARA_SPACE, ListKind, MAX_LIST_INDENT, MAX_PARA_SPACE, Orientation, PAGE_FIELD, ParaKind, Style, TextBox,
};
use crate::numbers::{Counting, Figures, Numbering};
use crate::platform::fs;
use crate::theme::{Theme, pal};

pub const DOCK_H: f32 = 48.0;
pub const DOCK_GAP: f32 = 14.0;
/// Space at the top/bottom of the window taken by the two docks.
pub const RESERVED: f32 = DOCK_GAP + DOCK_H + 10.0;
/// The smallest the window gets: the docks then still hold File, "⋯" and a little of the name on
/// top, and Scratchpad, Fit, the zoom and "+" below.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const MIN_WINDOW: [f32; 2] = [340.0, 400.0];

/// Room left on either side of a window or a dialog on a phone, whose screen is narrower than they are.
const WINDOW_GUTTER: f32 = 8.0;

/// The width for the contents of a window `w` wide, no more than the screen has for them inside a
/// frame with `margin` on either side: on a phone the window shows whole.
pub fn fit_width(ctx: &egui::Context, w: f32, margin: f32) -> f32 {
    w.min(ctx.content_rect().width() - 2.0 * (WINDOW_GUTTER + margin)).max(120.0)
}

/// `fit_width` for an `egui::Window`, in its own frame.
pub fn window_width(ctx: &egui::Context, w: f32) -> f32 {
    let m = ctx.global_style().spacing.window_margin;
    fit_width(ctx, w, (m.leftf() + m.rightf()) / 2.0 + 1.0)
}

/// How wide the corner is that closes a window under a finger: about a fingertip.
const FINGER_CLOSE: f32 = 44.0;

/// Whether a finger tapped near the cross of the window `window` (its `Window::id`), to close it.
/// egui's cross answers for itself alone, an icon's width, and a finger on a phone misses it more
/// often than not: the window around it takes the tap, and nothing happens. While the pointer is a
/// finger, the corner of the title bar around the cross, and a little beyond the window's edge,
/// closes the window too. With a mouse the cross is left as it is, lit when it is pointed at.
/// Call it first in the window's contents, which begin under the title bar.
pub fn finger_close(ui: &mut egui::Ui, window: Id) -> bool {
    if !crate::platform::pressed_by_finger() {
        return false;
    }
    let Some(outer) = ui.ctx().memory(|m| m.area_rect(window)) else { return false };
    let reach = 8.0;
    let corner = Rect::from_min_max(pos2(outer.right() - FINGER_CLOSE, outer.top() - reach), pos2(outer.right() + reach, ui.max_rect().top()));
    // In the window's layer, over the window itself; outside the window's own rect it is clipped
    // away unless the corner is its clip.
    let mut over = ui.new_child(UiBuilder::new().max_rect(corner));
    over.set_clip_rect(corner);
    over.interact(corner, window.with("finger_close"), Sense::click()).clicked()
}
/// Where the page bar is docked: lying under the pages, or standing at the left or right.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum BarSide {
    #[default]
    Bottom,
    Left,
    Right,
}

/// The page bar's place, and where it is kept.
pub struct BarPlace {
    pub side: BarSide,
    pub file: Option<PathBuf>,
}

impl BarPlace {
    /// The place kept in the data folder, beside the theme (`page_bar.json`).
    pub fn new() -> Self {
        Self::kept_in(crate::versions::default_dir().and_then(|d| d.parent().map(|p| p.join("page_bar.json"))))
    }

    pub fn kept_in(file: Option<PathBuf>) -> Self {
        let side = file.as_ref().and_then(|f| fs::read_to_string(f).ok()).and_then(|j| serde_json::from_str(&j).ok());
        Self { side: side.unwrap_or_default(), file }
    }

    /// Dock the bar at `side`, and keep it there for next time.
    pub fn put(&mut self, side: BarSide) {
        self.side = side;
        if let (Some(file), Ok(json)) = (&self.file, serde_json::to_string(&side)) {
            let _ = file.parent().map(fs::create_dir_all);
            let _ = fs::write(file, json);
        }
    }
}

/// Widest the docks get.
pub const DOCK_MAX_W: f32 = 1180.0;
/// The toolbar's groups of tools, in the order they show; the last ones go into "⋯" first.
/// File, font, letters, paragraph, page and insert, note and find, scenes.
pub const GROUPS: usize = 7;
/// Room between two tools, or two groups.
const TOOL_GAP: f32 = 8.0;
/// The width of the font list.
const FONT_W: f32 = 128.0;
/// The width of the line before the paragraph and page groups.
const LINE_W: f32 = 5.0;
/// The "⋯" button's width.
const MORE_W: f32 = 30.0;
/// The height of a row in the second dock.
const MORE_LINE: f32 = 40.0;
/// Room between the tools and the document's name.
const NAME_GAP: f32 = 16.0;
/// How fast a name too long for its room runs past, in points a second.
const NAME_SPEED: f32 = 18.0;
/// How long a name too long for its room stands still between passes, in seconds.
const NAME_PAUSE: f32 = 3.0;
/// Undo and Redo on a phone's toolbar, with the room before them.
const HISTORY_W: f32 = TOOL_GAP + 30.0 + 4.0 + 30.0;

/// How the screen is held, which lays out the docks and fits the page (R32).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Held {
    /// A computer's window, or a tablet's screen.
    #[default]
    Desk,
    /// A window narrower than `view::NARROW`: a phone held upright.
    Upright,
    /// A phone on its side: wider than that, but its screen's short side is not. The keyboard
    /// leaves the page a strip, so while the writer writes the docks are put away.
    Sideways,
}

/// How the window in `area` is held. By the width and the device's screen, never the height: a
/// phone's keyboard takes half of it, and the docks changed when it came up.
pub fn held(ctx: &egui::Context, area: Rect) -> Held {
    if area.width() < crate::view::NARROW {
        Held::Upright
    } else if crate::platform::screen_short_side(ctx).is_some_and(|s| s < crate::view::NARROW) {
        Held::Sideways
    } else {
        Held::Desk
    }
}

/// The round button that brings the tools back on a phone on its side, while they are away.
const TOOLS_BUTTON: f32 = 40.0;
/// A paragraph-format change picked in the toolbar.
#[derive(Clone, Copy)]
enum ParaChange {
    Align(Align),
    Spacing(f32),
    SpaceBefore(f32),
    SpaceAfter(f32),
    List(ListKind),
    Indent(i8),
    Kind(ParaKind),
}

/// State of the "Custom spacing" dialog while open.
#[derive(Clone, Debug)]
pub struct CustomSpacing {
    pub line: String,
    pub before: String,
    pub after: String,
    pub focused: bool,
}

impl CustomSpacing {
    pub fn from_para(line: f32, before: f32, after: f32) -> Self {
        Self { line: fmt_spacing(line), before: fmt_spacing(before), after: fmt_spacing(after), focused: false }
    }
}

fn fmt_spacing(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[derive(Clone, Copy)]
enum Icon {
    Align(Align),
    Bullets,
    Numbers,
    Checklist,
    Indent,
    Outdent,
    Brush,
    Pad,
    /// An arrow curving back (`false`, undo) or on (`true`, redo).
    History(bool),
}

/// Draw an icon into a 30x30 square.
fn paint_icon(p: &egui::Painter, rect: Rect, icon: Icon, ink: Color32) {
    let stroke = Stroke::new(1.6, ink);
    let area = rect.shrink2(vec2(8.0, 8.0));
    match icon {
        Icon::Align(a) => {
            for (k, w) in [1.0, 0.62, 0.86, 0.5].into_iter().enumerate() {
                let w = if a == Align::Justify { 1.0 } else { w } * area.width();
                let x0 = match a {
                    Align::Left | Align::Justify => area.left(),
                    Align::Center => area.center().x - w / 2.0,
                    Align::Right => area.right() - w,
                };
                let y = area.top() + 1.0 + k as f32 * (area.height() - 2.0) / 3.0;
                p.line_segment([pos2(x0, y), pos2(x0 + w, y)], stroke);
            }
        }
        Icon::Bullets | Icon::Numbers => {
            for k in 0..3 {
                let y = area.top() + 2.0 + k as f32 * (area.height() - 4.0) / 2.0;
                if matches!(icon, Icon::Bullets) {
                    p.circle_filled(pos2(area.left() + 1.5, y), 1.7, ink);
                } else {
                    p.text(pos2(area.left() + 1.0, y), egui::Align2::LEFT_CENTER, (k + 1).to_string(), FontId::proportional(8.0), ink);
                }
                p.line_segment([pos2(area.left() + 6.5, y), pos2(area.right(), y)], stroke);
            }
        }
        Icon::Checklist => {
            let thin = Stroke::new(1.3, ink);
            for k in 0..2 {
                let y = area.top() + 3.0 + k as f32 * (area.height() - 6.0);
                let box_r = Rect::from_center_size(pos2(area.left() + 2.5, y), vec2(5.2, 5.2));
                p.rect_stroke(box_r, 0.8, thin, egui::StrokeKind::Inside);
                if k == 0 {
                    p.add(egui::Shape::line(
                        vec![pos2(box_r.left() + 1.1, box_r.center().y), pos2(box_r.center().x - 0.2, box_r.bottom() - 1.2), pos2(box_r.right() - 0.9, box_r.top() + 1.1)],
                        Stroke::new(1.2, ink),
                    ));
                }
                p.line_segment([pos2(area.left() + 7.5, y), pos2(area.right(), y)], stroke);
            }
        }
        Icon::Indent | Icon::Outdent => {
            let arrow = Stroke::new(1.4, ink);
            let cy = area.center().y;
            if matches!(icon, Icon::Indent) {
                p.add(egui::Shape::line(vec![pos2(area.left(), cy - 2.8), pos2(area.left() + 3.2, cy), pos2(area.left(), cy + 2.8)], arrow));
            } else {
                p.add(egui::Shape::line(vec![pos2(area.left() + 3.2, cy - 2.8), pos2(area.left(), cy), pos2(area.left() + 3.2, cy + 2.8)], arrow));
            }
            for k in 0..3 {
                let y = area.top() + 2.0 + k as f32 * (area.height() - 4.0) / 2.0;
                p.line_segment([pos2(area.left() + 6.0, y), pos2(area.right(), y)], stroke);
            }
        }
        Icon::Brush => {
            // A broad brush, bristles down: the head, its band, and the handle above.
            let (l, r, t, b) = (area.left() + 1.0, area.right() - 1.0, area.top(), area.bottom());
            let head = vec![pos2(l, b - 5.0), pos2(r, b - 5.0), pos2(r, b - 1.0), pos2(r - 2.0, b), pos2(l + 2.0, b), pos2(l, b - 1.0)];
            p.add(egui::Shape::convex_polygon(head, ink, Stroke::NONE));
            p.rect_stroke(Rect::from_min_max(pos2(l + 1.0, b - 8.5), pos2(r - 1.0, b - 6.0)), 1.0, stroke, egui::StrokeKind::Inside);
            let x = area.center().x;
            p.line_segment([pos2(x, t), pos2(x, b - 8.5)], Stroke::new(3.0, ink));
        }
        Icon::History(on) => {
            // A hook: along the top, round and back underneath; the arrowhead at the top's start.
            // Drawn for undo in a 14-point square and turned round for redo.
            let at = |x: f32, y: f32| {
                let x = if on { 14.0 - x } else { x };
                pos2(area.left() + x * area.width() / 14.0, area.top() + y * area.height() / 14.0)
            };
            let mut hook = vec![at(1.5, 4.5)];
            hook.extend((0..=10).map(|k| {
                let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * k as f32 / 10.0;
                at(8.5 + 3.75 * a.cos(), 8.25 + 3.75 * a.sin())
            }));
            hook.push(at(4.0, 12.0));
            p.add(egui::Shape::line(hook, stroke));
            p.add(egui::Shape::line(vec![at(4.5, 1.5), at(1.5, 4.5), at(4.5, 7.5)], stroke));
        }
        Icon::Pad => {
            // A pad of paper: the sheet, its binding along the top, and lines written on it.
            let sheet = area.shrink2(vec2(1.0, 0.0));
            p.rect_stroke(sheet, 2.0, stroke, egui::StrokeKind::Inside);
            p.line_segment([sheet.left_top() + vec2(0.0, 3.5), sheet.right_top() + vec2(0.0, 3.5)], stroke);
            for k in 0..3 {
                let y = sheet.top() + 6.5 + k as f32 * 2.6;
                p.line_segment([pos2(sheet.left() + 3.0, y), pos2(sheet.right() - 3.0, y)], Stroke::new(1.0, ink));
            }
        }
    }
}

/// A square toolbar button with a drawn icon.
fn icon_button(ui: &mut egui::Ui, icon: Icon, selected: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    let fill = if selected { pal().accent } else if resp.hovered() && ui.is_enabled() { pal().btn_hover } else { pal().btn };
    let ink = if selected { pal().on_accent } else if ui.is_enabled() { pal().text } else { pal().text_dim };
    ui.painter().rect_filled(rect, 8.0, fill);
    paint_icon(ui.painter(), rect, icon, ink);
    resp.on_hover_text(tip)
}

/// A toolbar button showing `icon` and a small arrow; clicking it opens a popup with more choices.
fn icon_dropdown(ui: &mut egui::Ui, icon: Icon, active: bool, tip: &str, popup: impl FnOnce(&mut egui::Ui)) {
    let (rect, resp) = ui.allocate_exact_size(vec2(46.0, 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let fill = if active { pal().accent } else if resp.hovered() || open { pal().btn_hover } else { pal().btn };
    let ink = if active { pal().on_accent } else { pal().text };
    ui.painter().rect_filled(rect, 8.0, fill);
    paint_icon(ui.painter(), Rect::from_min_size(rect.min, vec2(30.0, 30.0)), icon, ink);
    let c = pos2(rect.right() - 9.0, rect.center().y);
    let s = Stroke::new(1.5, ink);
    ui.painter().line_segment([pos2(c.x - 3.5, c.y - 1.5), pos2(c.x, c.y + 2.0)], s);
    ui.painter().line_segment([pos2(c.x, c.y + 2.0), pos2(c.x + 3.5, c.y - 1.5)], s);
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(popup);
    if !open {
        resp.on_hover_text(tip);
    }
}

/// Text colours offered in the toolbar, named for their tooltips. Dark enough to read on paper.
/// Black is the usual ink (no colour of its own), to go back to it.
const TEXT_COLORS: [(&str, Option<[u8; 3]>); 11] = [
    ("Black", None),
    ("Dark red", Some([150, 28, 28])),
    ("Red", Some([205, 40, 40])),
    ("Orange", Some([215, 110, 15])),
    ("Gold", Some([180, 135, 0])),
    ("Green", Some([40, 125, 60])),
    ("Teal", Some([0, 120, 125])),
    ("Blue", Some([35, 90, 200])),
    ("Navy", Some([25, 40, 110])),
    ("Purple", Some([115, 50, 160])),
    ("Grey", Some([105, 105, 110])),
];

fn ink_of(color: Option<[u8; 3]>) -> Color32 {
    color.map_or(crate::theme::INK, |[r, g, b]| Color32::from_rgb(r, g, b))
}

/// Highlights offered in the colour menu, named for their tooltips: light, as a marker's, so the
/// ink reads on them. The first takes the highlight away.
const HIGHLIGHTS: [(&str, Option<[u8; 3]>); 8] = [
    ("No highlight", None),
    ("Yellow highlight", Some(crate::model::MARKER)),
    ("Green highlight", Some([186, 236, 160])),
    ("Turquoise highlight", Some([170, 230, 230])),
    ("Blue highlight", Some([182, 214, 248])),
    ("Pink highlight", Some([250, 194, 218])),
    ("Orange highlight", Some([255, 206, 152])),
    ("Lilac highlight", Some([218, 200, 244])),
];

/// A colour picked in a menu, if one was: `Some(None)` is none (the usual ink, no highlight).
type Picked = Option<Option<[u8; 3]>>;

fn highlight_of(color: Option<[u8; 3]>) -> Color32 {
    color.map_or(crate::theme::PAPER, |[r, g, b]| Color32::from_rgb(r, g, b))
}

/// The colour button: an "A" over a bar in the colour of the text at the caret (light for the usual
/// ink, which would not show on the dock), on its highlight if it has one. Its popup sets the
/// letters' colour (`Some(None)` is the usual ink again) and the highlight behind them (`Some(None)`
/// takes it away), as `(colour, highlight)`. Both are in one button: a second widened the toolbar,
/// which moved the Page menu too far right for the themes' menu (`THEME_BUTTON_CHARS`).
fn color_dropdown(ui: &mut egui::Ui, color: Option<[u8; 3]>, highlight: Option<[u8; 3]>) -> (Picked, Picked) {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Text colour"));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let p = ui.painter();
    p.rect_filled(rect, 8.0, if resp.hovered() || open { pal().btn_hover } else { pal().btn });
    let letter = rect.center() - vec2(0.0, 3.0);
    // On a highlight the letter is the page's ink, which reads on it; else the dock's.
    let ink = if highlight.is_some() {
        p.rect_filled(Rect::from_center_size(letter, vec2(16.0, 16.0)), 2.0, highlight_of(highlight));
        crate::theme::INK
    } else {
        pal().text
    };
    p.text(letter, egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(15.0), ink);
    let bar = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 7.0), vec2(16.0, 3.5));
    p.rect_filled(bar, 1.0, color.map_or(pal().text, |_| ink_of(color)));
    let (mut pick, mut mark) = (None, None);
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let heading = |ui: &mut egui::Ui, t: &str| ui.label(egui::RichText::new(t).size(12.0).color(pal().text_dim));
        heading(ui, "Text colour");
        pick = swatches(ui, &TEXT_COLORS, color, ink_of);
        pick = other_colour(ui, "Other colour", ink_of(color)).map(Some).or(pick);
        ui.separator();
        heading(ui, "Highlight");
        mark = swatches(ui, &HIGHLIGHTS, highlight, highlight_of);
        mark = other_colour(ui, "Other highlight", highlight_of(highlight.or(Some(crate::model::MARKER)))).map(Some).or(mark);
    });
    if !open {
        resp.on_hover_text("Text colour and highlight");
    }
    (pick, mark)
}

/// A row of `colours` to pick from, each drawn in `fill`, the one in use (`current`) outlined. A
/// highlight's none is blank paper, struck through. It gives the one clicked, and closes the menu.
fn swatches(ui: &mut egui::Ui, colours: &[(&str, Option<[u8; 3]>)], current: Option<[u8; 3]>, fill: fn(Option<[u8; 3]>) -> Color32) -> Picked {
    let mut pick = None;
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(6.0 * 26.0);
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for &(name, c) in colours {
            let (r, swatch) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
            swatch.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
            ui.painter().rect_filled(r, 4.0, fill(c));
            if c.is_none() && fill(None) == crate::theme::PAPER {
                ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_gray(170)), egui::StrokeKind::Inside);
                let strike = [r.left_bottom() + vec2(4.0, -4.0), r.right_top() + vec2(-4.0, 4.0)];
                ui.painter().line_segment(strike, Stroke::new(1.5, Color32::from_rgb(205, 40, 40)));
            }
            if current == c || swatch.hovered() {
                ui.painter().rect_stroke(r.expand(1.5), 5.0, Stroke::new(1.5, pal().text), egui::StrokeKind::Outside);
            }
            if swatch.on_hover_text(name).clicked() {
                pick = Some(c);
                ui.close();
            }
        }
    });
    pick
}

/// Any other colour, from `shown`, picked in the popup itself: a picker opening its own popup
/// closed this one on the first click, as a click outside it.
fn other_colour(ui: &mut egui::Ui, title: &str, shown: Color32) -> Option<[u8; 3]> {
    let mut picked = None;
    egui::CollapsingHeader::new(title).show(ui, |ui| {
        let mut other = shown;
        if egui::color_picker::color_picker_color32(ui, &mut other, egui::color_picker::Alpha::Opaque) {
            picked = Some([other.r(), other.g(), other.b()]);
        }
    });
    picked
}

/// The writer's own themes as the gallery shows them: what is on the shelf, the little pictures of
/// them, the one in use, and whether one is being imported.
struct Yours<'a> {
    entries: &'a [crate::own::Entry],
    thumbs: &'a std::collections::HashMap<String, egui::TextureHandle>,
    chosen: Option<&'a str>,
    importing: bool,
}

/// A theme drawn as a little desk with its dock, a page and the accent, over its picture if it has
/// one, `wide` points wide.
fn theme_tile(ui: &mut egui::Ui, wide: f32, name: &str, about: &str, c: crate::theme::Palette, picture: Option<egui::TextureId>, chosen: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(wide, (wide * 0.56).round()), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    paint_tile(&ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())), rect, c, picture, egui::CornerRadius::same(6));
    if chosen {
        // No further out than what a scrolled list draws around itself (three points): its edges would be cut.
        ui.painter().rect_stroke(rect.expand(1.0), 7.0, Stroke::new(2.0, pal().accent), egui::StrokeKind::Outside);
    } else if resp.hovered() {
        ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0, pal().text_dim), egui::StrokeKind::Outside);
    }
    let resp = if about.is_empty() { resp } else { resp.on_hover_text(about) };
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A theme's name under its tile, in one line as wide as it: cut short if it is longer than that
/// (or than leaves `keep` points at its end), and then said whole when pointed at. The line's place.
fn theme_name(ui: &mut egui::Ui, wide: f32, keep: f32, name: &str, chosen: bool) -> Rect {
    let (line, _) = ui.allocate_exact_size(vec2(wide, THEME_NAME_H), Sense::hover());
    let ink = if chosen { pal().text } else { pal().text_dim };
    let label = egui::Label::new(egui::RichText::new(name).size(12.0).color(ink)).truncate().selectable(false);
    let room = line.with_max_x(line.right() - keep);
    // A child laid over the line: its own width, the name's, moves nothing.
    ui.new_child(UiBuilder::new().max_rect(room).layout(egui::Layout::left_to_right(egui::Align::Center))).add(label);
    line
}

/// A theme's tile drawn into `rect`, whatever its size (the menu's tiles are 150 points wide, the
/// gallery's cards wider): its picture, rounded as `round` says, or else its desk, dock and page.
pub fn paint_tile(p: &egui::Painter, rect: Rect, c: crate::theme::Palette, picture: Option<egui::TextureId>, round: egui::CornerRadius) {
    let s = rect.width() / 150.0;
    p.rect_filled(rect, round, c.desk);
    if let Some(picture) = picture {
        // The picture's middle, as the desk shows it, cut to the tile.
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.add(egui::epaint::RectShape::filled(rect, round, Color32::WHITE).with_texture(picture, uv));
    } else {
        let glow = Rect::from_min_max(rect.min, pos2(rect.right(), rect.center().y));
        p.rect_filled(glow, egui::CornerRadius { sw: 0, se: 0, ..round }, c.desk_top.gamma_multiply(0.7));
    }
    let dock = Rect::from_min_size(rect.min + vec2(14.0, 7.0) * s, vec2(rect.width() - 28.0 * s, 14.0 * s));
    p.rect_filled(dock, 5.0 * s, c.dock);
    p.rect_stroke(dock, 5.0 * s, Stroke::new(1.0, c.dock_edge), egui::StrokeKind::Inside);
    for (j, fill) in [c.btn, c.btn, c.accent, c.btn].into_iter().enumerate() {
        let b = Rect::from_min_size(dock.min + vec2(4.0 + j as f32 * 13.0, 3.0) * s, vec2(10.0, 8.0) * s);
        p.rect_filled(b, 2.0 * s, fill);
    }
    let line = Rect::from_min_size(pos2(dock.right() - 34.0 * s, dock.center().y - 1.0 * s), vec2(28.0, 2.0) * s);
    p.rect_filled(line, 1.0 * s, c.text_dim);
    // The page stands on the tile's floor, however high the tile is for its width.
    let page_h = (rect.bottom() - dock.bottom() - 7.0 * s).min(52.0 * s);
    let page = Rect::from_min_size(pos2(rect.center().x - 22.0 * s, dock.bottom() + 7.0 * s), vec2(44.0 * s, page_h));
    p.rect_filled(page, 1.0 * s, crate::theme::PAPER);
    for j in 0..6 {
        let w = if j == 5 { 18.0 } else { 34.0 };
        let y = page.top() + (7.0 + j as f32 * 6.0) * s;
        p.rect_filled(Rect::from_min_size(pos2(page.left() + 5.0 * s, y), vec2(w, 1.5) * s), 0.0, Color32::from_gray(190));
    }
    if picture.is_none() {
        p.circle_filled(pos2(page.right() + 12.0 * s, page.bottom() - 6.0 * s), 4.0 * s, c.accent);
        p.circle_filled(pos2(page.left() - 12.0 * s, page.top() + 10.0 * s), 2.5 * s, c.caret);
    }
}

/// The themes' menu: how wide a tile is when there is room for three to a row, the gap between two
/// tiles, and how high the line of a theme's name is.
const THEME_TILE: f32 = 108.0;
const THEME_GAP: f32 = 10.0;
const THEME_NAME_H: f32 = 18.0;
/// How many letters of the theme's name the Page menu's button shows.
const THEME_BUTTON_CHARS: usize = 16;

/// A theme's name on the Page menu's button, a long one cut short: the button would be so wide that
/// the themes had no room beside it, and opened over the menu instead.
pub fn theme_button(name: &str) -> String {
    if name.chars().count() <= THEME_BUTTON_CHARS {
        return name.to_owned();
    }
    name.chars().take(THEME_BUTTON_CHARS - 1).collect::<String>().trim_end().to_owned() + "\u{2026}"
}

/// How wide the themes' menu is: three tiles and the room for a scroll bar beside them, or what a
/// phone's screen has.
fn themes_wide(ui: &egui::Ui) -> f32 {
    let m = ui.spacing().menu_margin;
    fit_width(ui.ctx(), 3.0 * THEME_TILE + 2.0 * THEME_GAP + themes_bar(ui), (m.leftf() + m.rightf()) / 2.0 + 1.0)
}

/// The room at the right of the tiles for a scroll bar, which would otherwise lie over the last one.
fn themes_bar(ui: &egui::Ui) -> f32 {
    ui.spacing().scroll.allocated_width() + 4.0
}

/// How many tiles go to a row of the themes' menu, and how wide each is.
fn theme_row(ui: &egui::Ui) -> (usize, f32) {
    let wide = themes_wide(ui) - themes_bar(ui);
    let columns = (((wide + THEME_GAP) / (THEME_TILE + THEME_GAP) + 0.01).floor() as usize).clamp(1, 3);
    (columns, ((wide - THEME_GAP * (columns - 1) as f32) / columns as f32).floor())
}

/// `n` tiles in rows, each drawn by `cell` in a column as wide as it.
fn theme_rows(ui: &mut egui::Ui, n: usize, mut cell: impl FnMut(&mut egui::Ui, usize, f32)) {
    let (columns, wide) = theme_row(ui);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for row in (0..n).step_by(columns) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(THEME_GAP, 1.0);
                for k in row..n.min(row + columns) {
                    ui.vertical(|ui| {
                        ui.set_width(wide);
                        cell(ui, k, wide);
                    });
                }
            });
        }
    });
}

/// The themes: the classic ones, of colours alone, the magic ones, or the writer's own, as the
/// switch at the top says (first those of the theme in use, then as last switched); the one clicked
/// becomes `theme`, and what is asked for among the writer's own is given back.
fn theme_gallery(ui: &mut egui::Ui, theme: &mut Theme, yours: &Yours) -> Option<crate::own::Ask> {
    use crate::own::Ask;
    let id = egui::Id::new("theme_gallery_shown");
    let first = if *theme == Theme::Own { 2u8 } else { u8::from(theme.magic()) };
    let mut shown = ui.data(|d| d.get_temp::<u8>(id)).unwrap_or(first);
    let mut ask = None;
    // As wide as its row of tiles, whichever it shows: a menu keeps the width of the widest thing it
    // ever held, so a long line under Yours would leave Classic and Magic wide and half empty.
    ui.set_width(themes_wide(ui));
    ui.horizontal(|ui| {
        ui.selectable_value(&mut shown, 0, "Classic").on_hover_text("Colours around the page");
        ui.selectable_value(&mut shown, 1, "Magic").on_hover_text("Themes that hide things to find");
        ui.selectable_value(&mut shown, 2, "Yours").on_hover_text("Themes you make yourself, or are given");
        if ui.button("Gallery\u{2026}").on_hover_text("Themes other writers made, to use").clicked() {
            ask = Some(Ask::Gallery);
            // Its window opens where the menu was: the menu goes.
            ui.close();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, shown));
    ui.separator();
    if shown == 2 {
        ui.horizontal_wrapped(|ui| {
            if yours.importing {
                ui.spinner();
                ui.label("Reading the theme\u{2026}");
            } else if ui.button("Import a theme\u{2026}").on_hover_text("A drawing (SVG) made for Caprice, from a file").clicked() {
                ask = Some(Ask::Import);
            }
            if ui.button("Have one made\u{2026}").on_hover_text("Say what you would like, and we make it: a theme that grows with your story").clicked() {
                ask = Some(Ask::Make);
                // Its window opens where the menu was: the menu goes.
                ui.close();
            }
            if ui.button("How to make one").clicked() {
                ask = Some(Ask::Guide);
            }
        });
        if yours.entries.is_empty() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Draw your own desk, with things that move and grow as you write, in any drawing program, or have an AI chat draw it. The template has everything to start from.").color(pal().text_dim).size(12.0));
            if ui.button("Get the template\u{2026}").clicked() {
                ask = Some(Ask::Template);
            }
            return ask;
        }
        yours_list(ui, theme, yours, &mut ask);
        return ask;
    }
    let magic = shown == 1;
    let themes: Vec<Theme> = Theme::ALL.into_iter().filter(|t| t.magic() == magic).collect();
    ui.add_space(2.0);
    theme_rows(ui, themes.len(), |ui, k, wide| {
        let (t, chosen) = (themes[k], *theme == themes[k]);
        if theme_tile(ui, wide, t.name(), t.about(), t.palette(), None, chosen).clicked() {
            *theme = t;
        }
        theme_name(ui, wide, 0.0, t.name(), chosen);
    });
    ask
}

/// The writer's own themes: those taken from the gallery, those made with Claude (for the writer:
/// made for them), and the drawings, apart, the newest of each first. Of many, each part shows its
/// first two rows until asked for the rest, so that all three are in sight together, and the list
/// scrolls rather than grow past the screen. Opened, it shows the theme in use.
fn yours_list(ui: &mut egui::Ui, theme: &Theme, yours: &Yours, ask: &mut Option<crate::own::Ask>) {
    type Holds = fn(&crate::own::Entry) -> bool;
    let sections: [(&str, Holds); 3] = [
        ("From Gallery", |e| e.from_gallery),
        ("Made for you", |e| e.program && !e.from_gallery),
        ("From SVG", |e| !e.program),
    ];
    // When it was first drawn and last, since it was last opened: for its first two frames the theme
    // in use is brought into sight (a menu is only measured in the first).
    let id = egui::Id::new("theme_gallery_yours_drawn");
    let now = ui.ctx().cumulative_pass_nr();
    let first = ui.data(|d| d.get_temp::<(u64, u64)>(id)).filter(|(_, last)| last + 1 >= now).map_or(now, |(first, _)| first);
    ui.data_mut(|d| d.insert_temp(id, (first, now)));
    let opened = now <= first + 1;
    // By the screen alone, with room for the dock above and what the menu holds above the list: by the
    // menu's own place, it would change with every frame as the menu moved up to make room for it.
    let high = (ui.ctx().content_rect().height() - 230.0).clamp(170.0, 680.0);
    egui::ScrollArea::vertical().id_salt("theme_gallery_yours").max_height(high).min_scrolled_height(high).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        let mut above = false;
        for (title, holds) in sections {
            let entries: Vec<&crate::own::Entry> = yours.entries.iter().rev().filter(|e| holds(e)).collect();
            if entries.is_empty() {
                continue;
            }
            if above {
                ui.add_space(6.0);
            }
            above = true;
            yours_section(ui, title, &entries, opened, theme, yours, ask);
        }
    });
}

/// Some of the writer's own themes, under their title and how many they are.
fn yours_section(ui: &mut egui::Ui, title: &str, entries: &[&crate::own::Entry], opened: bool, theme: &Theme, yours: &Yours,
    ask: &mut Option<crate::own::Ask>) {
    let in_use = |e: &crate::own::Entry| *theme == Theme::Own && yours.chosen == Some(e.id.as_str());
    let few = 2 * theme_row(ui).0;
    let id = egui::Id::new(("theme_gallery_yours_all", title));
    let mut all = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    all |= opened && entries.iter().skip(few).any(|e| in_use(e));
    ui.horizontal(|ui| {
        ui.set_width(themes_wide(ui) - themes_bar(ui));
        ui.spacing_mut().interact_size.y = 22.0;
        ui.spacing_mut().button_padding.y = 2.0;
        ui.label(egui::RichText::new(title).size(12.0).strong());
        ui.label(egui::RichText::new(entries.len().to_string()).size(12.0).color(pal().text_dim));
        if entries.len() > few {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let words = if all { "Show fewer".to_owned() } else { format!("Show all {}", entries.len()) };
                let button = egui::Button::new(egui::RichText::new(words.as_str()).size(12.0).color(pal().text_dim));
                let resp = ui.add(button).on_hover_cursor(egui::CursorIcon::PointingHand);
                // Three parts may all say the same: a screen reader is told which.
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{words}, {title}")));
                if resp.clicked() {
                    all = !all;
                }
            });
        }
    });
    ui.data_mut(|d| d.insert_temp(id, all));
    let shown = if all { entries.len() } else { entries.len().min(few) };
    theme_rows(ui, shown, |ui, k, wide| {
        let e = entries[k];
        // Known by the theme, not by its place, which changes as others come and go.
        ui.push_id(&e.id, |ui| {
            let about = if e.author.is_empty() { e.about.clone() } else { format!("{} \u{2014} by {}", e.about, e.author) };
            let chosen = in_use(e);
            let picture = yours.thumbs.get(&e.id).map(|t| t.id());
            let tile = theme_tile(ui, wide, e.shown_name(), about.trim_start_matches(" \u{2014} "), e.palette(), picture, chosen);
            if tile.clicked() {
                *ask = Some(crate::own::Ask::Use(e.id.clone()));
            }
            let cell = Rect::from_min_max(tile.rect.min, tile.rect.max + vec2(0.0, THEME_NAME_H + 1.0));
            if opened && chosen {
                ui.scroll_to_rect_animation(cell, None, egui::style::ScrollAnimation::none());
            }
            let id = ui.id().with("more");
            let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
            // Thirty of them at once are a lot of dots: they show where the pointer is, or on every
            // theme for a finger, which points at nothing before it presses.
            let more = open || ui.rect_contains_pointer(cell) || crate::platform::pressed_by_finger() || ui.memory(|m| m.has_focus(id));
            let line = theme_name(ui, wide, if more { THEME_MORE_W } else { 0.0 }, e.shown_name(), chosen);
            yours_more(ui, e, id, line.with_min_x(line.right() - THEME_MORE_W), more, open, ask);
        });
    });
}

/// How wide the "⋯" beside a theme's name is.
const THEME_MORE_W: f32 = 26.0;

/// The "⋯" of one of the writer's own themes, and its menu. It opens on a click alone: egui's own
/// button opens as soon as it is pointed at, and the pointer passes many on its way to a tile.
fn yours_more(ui: &mut egui::Ui, e: &crate::own::Entry, id: egui::Id, rect: Rect, drawn: bool, open: bool, ask: &mut Option<crate::own::Ask>) {
    use crate::own::Ask;
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("More for {}", e.shown_name())));
    let lit = open || resp.hovered() || resp.has_focus();
    if lit {
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 1.0)), 5.0, pal().btn_hover);
    }
    for k in if drawn { &[-1.0, 0.0, 1.0][..] } else { &[] } {
        ui.painter().circle_filled(rect.center() + vec2(k * 4.5, 0.0), 1.4, if lit { pal().text } else { pal().text_dim });
    }
    if !open && !resp.clicked() {
        return;
    }
    // Only the part of it in sight: egui goes by where the pointer is, and one scrolled away would
    // be pointed at through what lies there.
    let mut seen = resp.clone();
    seen.rect = seen.rect.intersect(ui.clip_rect());
    let shown = seen.rect.is_positive() && egui::containers::menu::SubMenu::new().show(ui, &seen, |ui| {
        // A drawing goes to a file; a program only to the gallery (R36), once.
        if !e.program && ui.button("Export\u{2026}").on_hover_text("Save its drawing, to change it or give it to someone").clicked() {
            *ask = Some(Ask::Export(e.id.clone()));
        }
        if e.program && !e.from_gallery {
            if e.sent.is_some() {
                ui.label(egui::RichText::new("Sent to the gallery").color(pal().text_dim));
            } else if ui.button("Send to the gallery\u{2026}").on_hover_text("For other writers to use, once Caprice has looked at it").clicked() {
                *ask = Some(Ask::Send(e.id.clone()));
                ui.close();
            }
        }
        if ui.button("Delete\u{2026}").clicked() {
            *ask = Some(Ask::Delete(e.id.clone()));
        }
    }).is_some();
    ui.data_mut(|d| d.insert_temp(id, shown));
}

/// Something picked in the Insert menu.
enum InsertAction {
    Picture,
    TextBox(BoxLook),
    /// A new header (true) or footer.
    Band(bool, Band),
    PageBreak,
    Markdown,
}

/// The looks a text box can have, each drawn as a small box with a few words in it, as the
/// headers' gallery does; the one clicked.
fn box_gallery(ui: &mut egui::Ui, typing: &Style) -> Option<BoxLook> {
    let mut pick = None;
    egui::Grid::new("box_gallery").num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
        for (k, look) in BoxLook::ALL.into_iter().enumerate() {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(look.name()).size(12.0).color(pal().text_dim));
                let (rect, resp) = ui.allocate_exact_size(vec2(170.0, 66.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, look.name()));
                let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                p.rect_filled(rect, 2.0, crate::theme::PAPER);
                let mut style = Style { size: 10.0, bold: false, italic: false, underline: false, color: None, ..typing.with_para(Default::default()) };
                style.para.align = if look == BoxLook::Quote { Align::Center } else { Align::Left };
                let text = "A few words set apart from the story.".into();
                let color = crate::textbox::first_color(look);
                let sample = TextBox { id: 0, at: 0, pos: vec2(12.0, 9.0), size: vec2(146.0, 46.0), text, style, look, color, behind: false, clear: false };
                for ink in crate::textbox::box_ink(ui.ctx(), &sample, 1.0, true) {
                    p.extend(ink.translate(rect.min.to_vec2()).shape());
                }
                if resp.hovered() {
                    ui.painter().rect_stroke(rect, 2.0, Stroke::new(1.0, pal().text_dim), egui::StrokeKind::Outside);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    pick = Some(look);
                }
            });
            if k % 2 == 1 {
                ui.end_row();
            }
        }
    });
    pick
}

#[derive(Clone, Copy)]
enum FileAction {
    Open,
    Save,
    SaveAs,
    ExportDocx,
    Print,
    Versions,
    Revert,
    Info,
    /// In the browser: the story as a file.
    Download,
    /// With a shelf (in the browser): a new blank story.
    New,
    /// With a shelf (in the browser): back to the welcome page and every story.
    Close,
    /// With a shelf and a server (in the browser): the Stories online window.
    Online,
}

/// What was clicked in the tools this frame, done once they are all drawn.
#[derive(Default)]
struct Tools {
    file: Option<FileAction>,
    font: Option<String>,
    size: Option<f32>,
    bold: bool,
    italic: bool,
    underline: bool,
    color: Option<Option<[u8; 3]>>,
    highlight: Option<Option<[u8; 3]>>,
    brush: bool,
    para: Option<ParaChange>,
    custom_spacing: bool,
    setup: Option<crate::model::PageSetup>,
    /// Numbering set from a page on, or taken off it (`None`).
    numbering: Option<(usize, Option<Numbering>)>,
    /// A page to turn to.
    turn_to: Option<usize>,
    insert: Option<InsertAction>,
    add_note: bool,
    find: bool,
    /// Undo (`false`) or redo (`true`), from a phone's toolbar.
    history: Option<bool>,
}

/// Whether group `g` has a line before it (see `tool_group`).
fn has_line(g: usize) -> bool {
    g == 3 || g == 4
}

/// The "⋯" button that opens the second row of tools.
fn more_button(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(MORE_W, 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "More tools"));
    let fill = if open { pal().accent } else if resp.hovered() { pal().btn_hover } else { pal().btn };
    let ink = if open { pal().on_accent } else { pal().text };
    ui.painter().rect_filled(rect, 8.0, fill);
    for k in [-1.0, 0.0, 1.0] {
        ui.painter().circle_filled(rect.center() + vec2(k * 5.5, 0.0), 1.7, ink);
    }
    resp.on_hover_text("More tools")
}

impl App {
    pub fn dock_rect(area: Rect, top: bool) -> Rect {
        let width = (area.width() - 48.0).clamp(0.0, DOCK_MAX_W);
        let y = if top { area.top() + DOCK_GAP + DOCK_H / 2.0 } else { area.bottom() - DOCK_GAP - DOCK_H / 2.0 };
        Rect::from_center_size(pos2(area.center().x, y), vec2(width, DOCK_H))
    }

    fn paint_dock(ui: &egui::Ui, rect: Rect) {
        // Too narrow to hold anything, it would be only a blob.
        if rect.width() < 40.0 {
            return;
        }
        let p = ui.painter();
        for k in 1..=5 {
            let g = rect.expand(k as f32 * 2.0).translate(vec2(0.0, 4.0));
            p.rect_filled(g, 16.0 + k as f32 * 2.0, Color32::from_black_alpha(20));
        }
        p.rect_filled(rect, 16.0, pal().dock);
        p.rect_stroke(rect, 16.0, Stroke::new(1.0, pal().dock_edge), egui::StrokeKind::Inside);
    }

    /// The formatting dock: one row of tools in groups, the document's name at its right end. Groups
    /// that do not fit, the last first, go into a second row that "⋯" opens under it. On a phone
    /// (`Held`) the row holds File, Undo and Redo, the name in the middle and "⋯" at the right end.
    /// The desktop's toolbar there held File and "⋯" with a wide gap after them, and the formatting
    /// was two taps away. While the docks are away, only the round button that brings them back.
    pub fn format_bar(&mut self, ui: &mut egui::Ui, area: Rect) {
        let ctx = ui.ctx().clone();
        if self.docks_away {
            self.more_tools = false;
            self.tools_bottom = area.top();
            self.tools_button(&ctx, area);
            return;
        }
        let rect = Self::dock_rect(area, true);
        Self::paint_dock(ui, rect);
        let inner = rect.shrink2(vec2(14.0, 0.0));
        let name = self.doc_name();
        let galley = ui.painter().layout_no_wrap(name.clone(), FontId::proportional(13.0), pal().text_dim);
        // The name is never hidden: when the tools need the room, it keeps about four characters.
        let name_w = galley.size().x;
        let four = (name_w / name.chars().count().max(1) as f32 * 4.0).min(name_w);

        // Which groups fit, by their widths as last drawn.
        let w = self.tool_w;
        // A group's width with the room before it, which holds a line unless the group starts a row.
        let cost = |g: usize, first: bool| w[g] + if first { 0.0 } else { TOOL_GAP + if has_line(g) { LINE_W + TOOL_GAP } else { 0.0 } };
        let phone = self.holding != Held::Desk;
        // On a phone the name has room on both sides, being between the tools and "⋯".
        let room = inner.width() - NAME_GAP - four - if phone { NAME_GAP } else { 0.0 };
        let all = (0..GROUPS).map(|g| cost(g, g == 0)).sum::<f32>();
        let shown = if all <= room + 0.5 && !phone {
            GROUPS
        } else {
            let mut used = MORE_W;
            (0..if phone { 1 } else { GROUPS }).take_while(|&g| { used += cost(g, false); used <= room + 0.5 }).count()
        };
        // With no room even for "⋯", the tools are put away until the window is wider.
        let more_fits = shown == GROUPS || MORE_W <= room + 0.5;
        // On a phone Undo and Redo come after File, if there is room for them too.
        let history = phone && shown == 1 && MORE_W + cost(0, false) + HISTORY_W <= room + 0.5;
        if shown == GROUPS || !more_fits {
            self.more_tools = false;
        }

        let mut tools = Tools::default();
        let mut end = inner.left();
        let mut more = None;
        ui.scope_builder(
            UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(TOOL_GAP, 8.0);
                for g in 0..shown {
                    self.tool_group(ui, g, g == 0, &mut tools);
                }
                if history {
                    self.history_tools(ui, &mut tools);
                }
                if shown < GROUPS && more_fits && !phone {
                    more = Some(more_button(ui, self.more_tools));
                }
                end = ui.min_rect().right();
            },
        );
        if phone && more_fits {
            let at = Rect::from_min_max(pos2(inner.right() - MORE_W, inner.top()), inner.max);
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            more = Some(ui.scope_builder(UiBuilder::new().max_rect(at).layout(layout), |ui| more_button(ui, self.more_tools)).inner);
        }
        let more_rect = more.as_ref().map(|r| r.rect);
        if more.is_some_and(|r| r.clicked()) {
            self.more_tools = !self.more_tools;
        }

        // The rest, in a second dock under the first, in as many rows as they need.
        let mut bottom = rect.bottom();
        if self.more_tools {
            // Rows as wide as the toolbar, but a group wider than that has a row of its own reaching
            // nearly across the window; one wider still is left out until the window is wider.
            let width = rect.width() - 28.0;
            let (outer_l, outer_r) = (area.left() + 8.0, area.right() - 8.0);
            let mut lines: Vec<Vec<usize>> = vec![vec![]];
            let mut x = 0.0;
            for g in (shown..GROUPS).filter(|&g| w[g] <= outer_r - outer_l - 28.0) {
                if x > 0.0 && x + cost(g, false) > width {
                    lines.push(vec![]);
                    x = 0.0;
                }
                x += cost(g, x == 0.0);
                lines.last_mut().unwrap().push(g);
            }
            let line_w = |l: &Vec<usize>| l.iter().enumerate().map(|(j, &g)| cost(g, j == 0)).sum::<f32>();
            let widest = lines.iter().map(line_w).fold(0.0, f32::max);
            // Under "⋯", as far as the toolbar reaches, or the window if it must.
            let left = more_rect.map_or(rect.left(), |r| r.left() - 14.0).min(rect.right() - widest - 28.0).max(rect.left());
            let left = left.min(outer_r - widest - 28.0).max(outer_l);
            let panel = Rect::from_min_size(pos2(left, rect.bottom() + 8.0), vec2(widest + 28.0, lines.len() as f32 * MORE_LINE + 8.0));
            // On a layer of its own, like the windows, so the page under it takes no clicks (R16).
            egui::Area::new(Id::new("more_tools")).order(egui::Order::Middle).fixed_pos(panel.min).show(&ctx, |ui| {
                Self::paint_dock(ui, panel);
                ui.allocate_rect(panel, Sense::click_and_drag());
                for (k, line) in lines.iter().enumerate() {
                    let row = Rect::from_min_size(pos2(panel.left() + 14.0, panel.top() + 4.0 + k as f32 * MORE_LINE), vec2(widest, MORE_LINE));
                    ui.scope_builder(UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                        ui.spacing_mut().item_spacing = vec2(TOOL_GAP, 8.0);
                        for (j, &g) in line.iter().enumerate() {
                            self.tool_group(ui, g, j == 0, &mut tools);
                        }
                    });
                }
            });
            bottom = panel.bottom();
            // A click on the pages closes it; one in a menu opened from it does not.
            let pressed = ui.input(|i| if i.pointer.primary_pressed() { i.pointer.interact_pos() } else { None });
            if let Some(at) = pressed {
                let elsewhere = !panel.contains(at) && !rect.contains(at);
                if elsewhere && ctx.layer_id_at(at).is_none_or(|l| l.order == egui::Order::Background) {
                    self.more_tools = false;
                }
            }
        }
        self.tools_bottom = bottom;
        self.apply_tools(&ctx, tools);

        // The name takes the room right of the tools, no more than it needs; if that is too little
        // for all of it, it runs past slowly, over and over. On a phone it is between the tools and
        // "⋯", in the middle of the dock as far as it can be.
        let slot = if phone {
            let right = more_rect.map_or(inner.right(), |r| r.left() - NAME_GAP);
            Rect::from_min_max(pos2(end + NAME_GAP, inner.top()), pos2(right.max(end + NAME_GAP), inner.bottom()))
        } else {
            let slot_left = more_rect.map_or(end, |r| r.right()) + NAME_GAP;
            Rect::from_min_max(pos2(slot_left.max(inner.right() - name_w), inner.top()), inner.max)
        };
        let y = rect.center().y - galley.size().y / 2.0;
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(slot.expand2(vec2(0.0, 6.0))));
        if slot.width() <= 0.0 {
            // No room for any of it.
        } else if name_w <= slot.width() + 0.5 {
            let x = if phone { (rect.center().x - name_w / 2.0).min(slot.right() - name_w).max(slot.left()) } else { inner.right() - name_w };
            p.galley(pos2(x, y), galley, pal().text_dim);
        } else {
            // The gap between one pass and the next is narrower than the room, so the room is never empty.
            let lap = name_w + (NAME_GAP * 2.0).min(slot.width() * 0.6);
            // Each pass begins with the start of the name standing still for a while.
            let t = ui.input(|i| i.time) as f32 % (NAME_PAUSE + lap / NAME_SPEED);
            let x = slot.left() - (t - NAME_PAUSE).max(0.0) * NAME_SPEED;
            p.galley(pos2(x, y), galley.clone(), pal().text_dim);
            p.galley(pos2(x + lap, y), galley, pal().text_dim);
            let wait = if t < NAME_PAUSE { NAME_PAUSE - t } else { 0.033 };
            ctx.request_repaint_after(std::time::Duration::from_secs_f32(wait));
        }
    }

    /// The page bar's dock with the bar at `side`: under the pages, or standing at a side, from
    /// under the toolbar (and its second row, when that is open) to the foot of the window.
    pub fn bar_rect(&self, area: Rect, side: BarSide) -> Rect {
        let x = match side {
            BarSide::Bottom => return Self::dock_rect(area, false),
            BarSide::Left => area.left() + DOCK_GAP,
            BarSide::Right => area.right() - DOCK_GAP - DOCK_H,
        };
        let top = (area.top() + RESERVED).max(self.tools_bottom + 10.0);
        Rect::from_min_max(pos2(x, top), pos2(x + DOCK_H, (area.bottom() - DOCK_GAP).max(top)))
    }

    /// The page bar. On a phone it holds the page count, the track and the buttons as icons, and
    /// while the writer writes upright (the keyboard up) the look of the letters and the paragraph
    /// instead, just above the keyboard. On its side, writing, it is away with the toolbar.
    pub fn page_bar(&mut self, ui: &mut egui::Ui, area: Rect) {
        if self.docks_away {
            return;
        }
        let rect = self.bar_rect(area, self.bar.side);
        Self::paint_dock(ui, rect);
        let lying = self.bar.side == BarSide::Bottom;
        let phone = self.holding != Held::Desk;
        if lying && phone && self.writing_by_finger(ui.ctx()) {
            self.phone_strip(ui, rect.shrink2(vec2(10.0, 0.0)));
            return;
        }
        self.bar_grip(ui, area, rect);
        if lying && phone {
            self.phone_scrollbar(ui, rect.shrink2(vec2(18.0, 0.0)));
        } else if lying {
            self.scrollbar(ui, rect.shrink2(vec2(18.0, 0.0)));
        } else {
            self.standing_scrollbar(ui, rect.shrink2(vec2(0.0, 18.0)));
        }
    }

    /// The grip at the start of the page bar. Dragged into the left or right quarter of the window,
    /// it docks the bar standing at that side; let go in between, the bar lies under the pages.
    /// While it is dragged, the place the bar would go is outlined.
    fn bar_grip(&mut self, ui: &mut egui::Ui, area: Rect, rect: Rect) {
        let lying = self.bar.side == BarSide::Bottom;
        if rect.width() < 40.0 || rect.height() < 40.0 {
            return;
        }
        let grip = if lying {
            Rect::from_center_size(pos2(rect.left() + 10.5, rect.center().y), vec2(12.0, 30.0))
        } else {
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 10.5), vec2(30.0, 12.0))
        };
        let resp = ui.interact(grip, Id::new("bar_grip"), Sense::drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Move the page bar"));
        let hot = resp.hovered() || resp.dragged();
        if hot {
            ui.output_mut(|o| o.cursor_icon = if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        let ink = if hot { pal().text_hot } else { pal().text_dim };
        for i in 0..2 {
            for j in 0..3 {
                let (a, b) = ((i as f32 - 0.5) * 5.0, (j as f32 - 1.0) * 5.0);
                ui.painter().circle_filled(grip.center() + if lying { vec2(a, b) } else { vec2(b, a) }, 1.3, ink);
            }
        }
        let side_at = |p: egui::Pos2| {
            if p.x < area.left() + area.width() / 4.0 {
                BarSide::Left
            } else if p.x > area.right() - area.width() / 4.0 {
                BarSide::Right
            } else {
                BarSide::Bottom
            }
        };
        let pointer = ui.input(|i| i.pointer.latest_pos());
        if resp.dragged() && let Some(p) = pointer {
            let ghost = self.bar_rect(area, side_at(p));
            ui.painter().rect_stroke(ghost.expand(3.0), 18.0, Stroke::new(2.0, pal().accent), egui::StrokeKind::Outside);
        }
        if resp.drag_stopped() && let Some(p) = pointer {
            let side = side_at(p);
            if side != self.bar.side {
                self.bar.put(side);
                // The pages make room for the bar, gliding there as for Fit.
                self.fit_settling = self.fit;
            }
        }
        resp.on_hover_text("Drag to the left or right to stand the page bar there, to the middle to lay it under the pages");
    }

    /// Draw tool group `g` (see `GROUPS`), noting what was clicked in `out`, and measure it.
    fn tool_group(&mut self, ui: &mut egui::Ui, g: usize, first: bool, out: &mut Tools) {
        // The paragraph and page groups are set apart by a line, unless they start a row. It is not
        // measured with the group, so a group is as wide wherever it is; one whose width changed
        // with its place moved back and forth between two rows, every frame.
        if !first && has_line(g) {
            let (rect, _) = ui.allocate_exact_size(vec2(LINE_W, 30.0), Sense::hover());
            ui.painter().vline(rect.center().x, rect.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);
        }
        // Following another device (R34), the tools that change the story are greyed.
        let can = self.can_edit();
        let r = ui.scope(|ui| {
            match g {
                0 => self.file_tools(ui, out),
                1 => {
                    ui.add_enabled_ui(can, |ui| self.font_tools(ui, out));
                }
                2 => {
                    ui.add_enabled_ui(can, |ui| self.letter_tools(ui, out));
                }
                3 => {
                    ui.add_enabled_ui(can, |ui| self.paragraph_tools(ui, out));
                }
                4 => {
                    ui.add_enabled_ui(can, |ui| {
                        out.setup = self.page_menu(ui, out);
                        self.insert_menu(ui, out);
                    });
                }
                5 => {
                    out.add_note |= ui.add_enabled(can, egui::Button::new("Note")).on_hover_text("Attach a note to the selection or line (Ctrl+Alt+N)").clicked();
                    out.find |= ui.button("Find").on_hover_text("Search (Ctrl+F)").clicked();
                }
                _ if self.claude || self.cloud.server.is_some() => {
                    self.scene_menu(ui);
                }
                // Nowhere to send a painting (tests without a server).
                _ => {
                    ui.add_enabled(false, egui::Button::new("Scene")).on_disabled_hover_text("Comes to the browser version later");
                }
            }
        });
        // Measured this frame, used the next; a changed width asks for one more frame.
        let width = r.response.rect.width();
        if (width - self.tool_w[g]).abs() > 0.5 {
            self.tool_w[g] = width;
            ui.ctx().request_repaint();
        }
    }

    /// Undo and Redo, as arrows: on a phone there are no keys for them.
    fn history_tools(&mut self, ui: &mut egui::Ui, out: &mut Tools) {
        let can = self.can_edit();
        let both = [(false, "Undo", "Undo (Ctrl+Z)", self.doc.history.can_undo()), (true, "Redo", "Redo (Ctrl+Y)", self.doc.history.can_redo())];
        // Close together, as a pair, the room before them as before any tool.
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (redo, name, tip, has) in both {
                let resp = ui.add_enabled_ui(can && has, |ui| icon_button(ui, Icon::History(redo), false, tip)).inner;
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, can && has, name));
                if resp.clicked() {
                    out.history = Some(redo);
                }
            }
        });
    }

    fn file_tools(&mut self, ui: &mut egui::Ui, out: &mut Tools) {
        egui::containers::menu::MenuButton::new("File").ui(ui, |ui| {
            ui.set_min_width(210.0);
            let items = [
                ("Open…", "Ctrl+O", FileAction::Open),
                ("Save", "Ctrl+S", FileAction::Save),
                ("Save as…", "", FileAction::SaveAs),
                ("Export as Word (.docx)…", "", FileAction::ExportDocx),
                ("Print…", "Ctrl+P", FileAction::Print),
                ("Versions…", "", FileAction::Versions),
                ("Drop changes since saving", "", FileAction::Revert),
                ("Document info…", "", FileAction::Info),
            ];
            // In the browser the story can also go to the computer as a file (`shelf.rs`), and a new
            // one begins here, as there is no other window to begin it in. (No Ctrl+N: the browser
            // keeps it for a new window.)
            let download = cfg!(target_arch = "wasm32").then_some(("Download a copy (.caprice)", "", FileAction::Download));
            let new = self.shelf.dir.is_some().then_some(("New", "", FileAction::New));
            let close = self.shelf.dir.is_some().then_some(("Close story", "", FileAction::Close));
            let online = (self.shelf.dir.is_some() && self.cloud.server.is_some()).then_some(("Stories online\u{2026}", "", FileAction::Online));
            for (label, shortcut, action) in new.into_iter().chain(close).chain(items).chain(download).chain(online) {
                let button = egui::Button::new(label).shortcut_text(shortcut).frame(false);
                if ui.add(button).clicked() {
                    out.file = Some(action);
                }
            }
        });
    }

    /// The style the toolbar shows and changes: the selected text box's, else the typing style.
    fn tool_style(&self) -> Style {
        self.boxes.selected.and_then(|id| self.text_box(id)).map_or_else(|| self.typing.clone(), |b| b.style.clone())
    }

    fn font_tools(&mut self, ui: &mut egui::Ui, out: &mut Tools) {
        let shown = self.tool_style();
        egui::ComboBox::from_id_salt("font")
            .selected_text(shown.font.to_string())
            .width(FONT_W)
            .show_ui(ui, |ui| {
                for (f, _) in &self.fonts.families {
                    if ui.selectable_label(*f == *shown.font, f).clicked() {
                        out.font = Some(f.clone());
                    }
                }
            });
        let mut size = shown.size;
        ui.add_sized(
            [58.0, 30.0],
            egui::DragValue::new(&mut size).range(6.0..=96.0).speed(0.15).max_decimals(1).suffix(" pt"),
        );
        if size != shown.size {
            out.size = Some(size);
        }
    }

    /// While the docks are away, a round button at the top left brings them back. It puts the
    /// keyboard away (`writing`), which leaves the room for them; a tap on the page brings the
    /// keyboard back and puts them away again. It stands beside the text, in the page's margin or on
    /// the desk, on a layer of its own so that the page under it takes no tap (R16).
    fn tools_button(&mut self, ctx: &egui::Context, area: Rect) {
        let at = area.min + vec2(DOCK_GAP - 4.0, DOCK_GAP - 4.0);
        egui::Area::new(Id::new("tools_button")).order(egui::Order::Middle).fixed_pos(at).show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2(TOOLS_BUTTON, TOOLS_BUTTON), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Show the tools"));
            let p = ui.painter();
            let r = TOOLS_BUTTON / 2.0;
            for k in 1..=4 {
                p.circle_filled(rect.center() + vec2(0.0, 3.0), r + k as f32 * 1.5, Color32::from_black_alpha(20));
            }
            p.circle_filled(rect.center(), r, if resp.hovered() { pal().btn_hover } else { pal().dock });
            p.circle_stroke(rect.center(), r - 0.5, Stroke::new(1.0, pal().dock_edge));
            let ink = if resp.hovered() { pal().text_hot } else { pal().text };
            for k in [-1.0, 0.0, 1.0] {
                let y = rect.center().y + k * 5.0;
                p.line_segment([pos2(rect.center().x - 7.0, y), pos2(rect.center().x + 7.0, y)], Stroke::new(1.6, ink));
            }
            if resp.clicked() {
                self.writing = None;
            }
        });
    }

    /// Whether the writer is writing on a touch screen, the keyboard up (`writing`, kept by
    /// `hold_keyboard`).
    pub fn writing_by_finger(&self, ctx: &egui::Context) -> bool {
        self.writing.is_some() && ctx.input(|i| i.has_touch_screen())
    }

    /// Bold, italic and underline, close together.
    fn letter_toggles(ui: &mut egui::Ui, t: &Style, out: &mut Tools) {
        let small = vec2(28.0, 30.0);
        ui.spacing_mut().item_spacing.x = 3.0;
        let b = egui::Button::new(egui::RichText::new("B").strong()).selected(t.bold).min_size(small);
        out.bold ^= ui.add(b).on_hover_text("Bold (Ctrl+B)").clicked();
        let i = egui::Button::new(egui::RichText::new("I").italics()).selected(t.italic).min_size(small);
        out.italic ^= ui.add(i).on_hover_text("Italic (Ctrl+I)").clicked();
        let u = egui::Button::new(egui::RichText::new("U").underline()).selected(t.underline).min_size(small);
        out.underline ^= ui.add(u).on_hover_text("Underline (Ctrl+U)").clicked();
    }

    /// The look of the letters, close together as one group.
    fn letter_tools(&mut self, ui: &mut egui::Ui, out: &mut Tools) {
        let t = &self.tool_style();
        Self::letter_toggles(ui, t, out);
        let (color, highlight) = color_dropdown(ui, t.color, t.highlight);
        (out.color, out.highlight) = (color.or(out.color), highlight.or(out.highlight));
        let tip = "Copy formatting: take up the look here, then select where it goes (Esc: put it down)";
        let brush = icon_button(ui, Icon::Brush, self.brush.is_some(), tip);
        brush.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Copy formatting"));
        out.brush ^= brush.clicked();
    }

    /// Paragraph format of the paragraph the caret is in. Alignment (with line spacing) and lists
    /// are one dropdown each, to save room.
    fn paragraph_tools(&mut self, ui: &mut egui::Ui, out: &mut Tools) {
        let term = self.doc.para_term_at(self.caret);
        let term_size = term.size;
        let mut attrs = term.para;
        if self.boxes.selected.is_some() {
            attrs.align = self.tool_style().para.align;
        }
        let para_change = &mut out.para;
        let open_custom = &mut out.custom_spacing;
        icon_dropdown(ui, Icon::Align(attrs.align), false, "Alignment and line spacing", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let aligns = [
                    (Align::Left, "Align left (Ctrl+L)"),
                    (Align::Center, "Center (Ctrl+E)"),
                    (Align::Right, "Align right (Ctrl+R)"),
                    (Align::Justify, "Justify (Ctrl+J)"),
                ];
                for (a, tip) in aligns {
                    if icon_button(ui, Icon::Align(a), attrs.align == a, tip).clicked() {
                        *para_change = Some(ParaChange::Align(a));
                    }
                }
            });
            ui.add_space(2.0);
            ui.label(egui::RichText::new("Line spacing").size(12.0).color(pal().text_dim));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for s in [1.0_f32, 1.15, 1.5, 2.0, 3.0] {
                    let label = fmt_spacing(s);
                    if ui.add(egui::Button::new(label).selected((attrs.spacing - s).abs() < 0.01).min_size(vec2(34.0, 28.0))).clicked() {
                        *para_change = Some(ParaChange::Spacing(s));
                    }
                }
            });
            ui.separator();
            ui.spacing_mut().item_spacing.y = 2.0;
            let menu_row = |ui: &mut egui::Ui, label: &str| {
                let (row, item) = ui.allocate_exact_size(vec2(216.0, 28.0), Sense::click());
                item.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
                if item.hovered() {
                    ui.painter().rect_filled(row, 6.0, pal().btn_hover);
                }
                ui.painter().text(pos2(row.left() + 8.0, row.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.0), pal().text);
                item.clicked()
            };
            let has_before = attrs.effective_space_before(term_size) > 0.01;
            let before_label = if has_before { "Remove space before paragraph" } else { "Add space before paragraph" };
            if menu_row(ui, before_label) {
                *para_change = Some(ParaChange::SpaceBefore(if has_before { 0.0 } else { DEFAULT_PARA_SPACE }));
                ui.close();
            }
            let has_after = attrs.space_after > 0.01;
            let after_label = if has_after { "Remove space after paragraph" } else { "Add space after paragraph" };
            if menu_row(ui, after_label) {
                *para_change = Some(ParaChange::SpaceAfter(if has_after { 0.0 } else { DEFAULT_PARA_SPACE }));
                ui.close();
            }
            ui.separator();
            if menu_row(ui, "Custom spacing") {
                *open_custom = true;
                ui.close();
            }
        });
        let list_icon = match attrs.list {
            ListKind::Numbered => Icon::Numbers,
            ListKind::Check | ListKind::Checked => Icon::Checklist,
            _ => Icon::Bullets,
        };
        icon_dropdown(ui, list_icon, attrs.list != ListKind::None, "Lists", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let b = icon_button(ui, Icon::Bullets, attrs.list == ListKind::Bullet, "Bulleted list (Ctrl+Shift+L)");
                b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Bulleted list"));
                if b.clicked() {
                    *para_change = Some(ParaChange::List(ListKind::Bullet));
                    ui.close();
                }
                let n = icon_button(ui, Icon::Numbers, attrs.list == ListKind::Numbered, "Numbered list");
                n.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Numbered list"));
                if n.clicked() {
                    *para_change = Some(ParaChange::List(ListKind::Numbered));
                    ui.close();
                }
                let c = icon_button(ui, Icon::Checklist, attrs.list.is_check(), "Checklist");
                c.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Checklist"));
                if c.clicked() {
                    *para_change = Some(ParaChange::List(ListKind::Check));
                    ui.close();
                }
            });
            if attrs.list != ListKind::None {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let can_out = attrs.indent > 0;
                    let out = ui.add_enabled_ui(can_out, |ui| icon_button(ui, Icon::Outdent, false, "Outdent (Shift+Tab)")).inner;
                    out.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, can_out, "Outdent"));
                    if out.clicked() {
                        *para_change = Some(ParaChange::Indent(-1));
                    }
                    let can_in = attrs.indent < MAX_LIST_INDENT;
                    let ind = ui.add_enabled_ui(can_in, |ui| icon_button(ui, Icon::Indent, false, "Indent (Tab)")).inner;
                    ind.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, can_in, "Indent"));
                    if ind.clicked() {
                        *para_change = Some(ParaChange::Indent(1));
                    }
                });
            }
        });

        let active = attrs.kind != ParaKind::Body;
        let (rect, resp) = ui.allocate_exact_size(vec2(72.0, 30.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Paragraph style"));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
        let fill = if active { pal().accent } else if resp.hovered() || open { pal().btn_hover } else { pal().btn };
        let ink = if active { pal().on_accent } else { pal().text };
        ui.painter().rect_filled(rect, 8.0, fill);
        let short = attrs.kind.short_name();
        ui.painter().text(pos2(rect.left() + 7.0, rect.center().y), egui::Align2::LEFT_CENTER, short, FontId::proportional(12.0), ink);
        let c = pos2(rect.right() - 8.5, rect.center().y);
        let s = Stroke::new(1.5, ink);
        ui.painter().line_segment([pos2(c.x - 3.0, c.y - 1.5), pos2(c.x, c.y + 2.0)], s);
        ui.painter().line_segment([pos2(c.x, c.y + 2.0), pos2(c.x + 3.0, c.y - 1.5)], s);
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let choices = [
                (ParaKind::Body, 13.0_f32, false, false, "Ctrl+Alt+0", "Normal body text"),
                (ParaKind::Title, 21.0, false, false, "", "Document title"),
                (ParaKind::Subtitle, 15.0, false, true, "", "Document subtitle"),
                (ParaKind::Heading, 17.5, true, false, "Ctrl+Alt+1", "Section heading"),
                (ParaKind::Subheading, 15.0, true, false, "Ctrl+Alt+2", "Subsection heading"),
                (ParaKind::Heading3, 13.5, true, true, "Ctrl+Alt+3", "Smaller section heading"),
                (ParaKind::ChapterTitle, 16.5, true, false, "", "Chapter title: starts a new chapter"),
            ];
            for (kind, sz, bold, muted, shortcut, tip) in choices {
                if kind == ParaKind::ChapterTitle {
                    ui.separator();
                }
                let selected = attrs.kind == kind;
                let (row, item) = ui.allocate_exact_size(vec2(204.0, (sz + 12.0).max(28.0)), Sense::click());
                item.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, kind.name()));
                let fill = if selected {
                    Some(pal().accent)
                } else if item.hovered() {
                    Some(pal().btn_hover)
                } else {
                    None
                };
                if let Some(fill) = fill {
                    ui.painter().rect_filled(row, 6.0, fill);
                }
                let ink = if selected {
                    pal().on_accent
                } else if muted {
                    pal().text_dim
                } else {
                    pal().text
                };
                let dim = if selected { pal().on_accent.gamma_multiply(0.8) } else { pal().text_dim };
                let mut text = egui::RichText::new(kind.name()).size(sz).color(ink);
                if bold {
                    text = text.strong();
                }
                let galley = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
                ui.painter().galley(pos2(row.left() + 8.0, row.center().y - galley.size().y / 2.0), galley, ink);
                if !shortcut.is_empty() {
                    ui.painter().text(pos2(row.right() - 8.0, row.center().y), egui::Align2::RIGHT_CENTER, shortcut, FontId::proportional(12.0), dim);
                }
                if item.on_hover_text(tip).clicked() {
                    *para_change = Some(ParaChange::Kind(kind));
                    ui.close();
                }
            }
        });
        if !open {
            resp.on_hover_text("Paragraph style: Normal text, Title, Subtitle, Heading 1-3, Chapter");
        }
    }

    /// The Insert menu: a picture, a text box, a header or footer (each from a gallery of looks),
    /// a page break.
    fn insert_menu(&mut self, ui: &mut egui::Ui, out: &mut Tools) {
        egui::containers::menu::MenuButton::new("Insert")
            .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
            .ui(ui, |ui| {
                ui.set_min_width(190.0);
                if ui.add(egui::Button::new("Picture…").frame(false)).clicked() {
                    out.insert = Some(InsertAction::Picture);
                    ui.close();
                }
                ui.menu_button("Text box", |ui| {
                    if let Some(look) = box_gallery(ui, &self.typing) {
                        out.insert = Some(InsertAction::TextBox(look));
                        ui.close();
                    }
                });
                for (label, top) in [("Header", true), ("Footer", false)] {
                    ui.menu_button(label, |ui| {
                        if let Some(band) = self.band_menu(ui, top) {
                            out.insert = Some(InsertAction::Band(top, band));
                        }
                    });
                }
                ui.separator();
                if ui.add(egui::Button::new("Page break").shortcut_text("Ctrl+Enter").frame(false)).clicked() {
                    out.insert = Some(InsertAction::PageBreak);
                    ui.close();
                }
                let markdown = egui::Button::new("Paste as Markdown").frame(false);
                let tip = "Text copied with **stars**, # signs and - dashes, pasted bold, in italics, as lists and chapter titles";
                if ui.add(markdown).on_hover_text(tip).clicked() {
                    out.insert = Some(InsertAction::Markdown);
                    ui.close();
                }
            });
    }

    /// The gallery of header (`top`) or footer looks, and once there is one its text, fields,
    /// colour and a way to take it off. The band as changed, if it was.
    fn band_menu(&self, ui: &mut egui::Ui, top: bool) -> Option<Band> {
        let band = if top { &self.doc.setup.header } else { &self.doc.setup.footer };
        let font = self.doc.contents_style().font;
        let mut new = band.clone();
        egui::Grid::new(("band_gallery", top)).num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
            for (k, look) in BandLook::ALL.into_iter().enumerate() {
                // A look not in use is shown with its own first text, and the colour chosen.
                let text = if band.is_on() && !band.text.is_empty() { band.text.clone() } else { crate::bands::first_text(look, top).to_owned() };
                let shown = Band { look, text, color: band.color };
                ui.vertical(|ui| {
                    if crate::bands::band_tile(ui, &shown, top, band.look == look, &font).clicked() {
                        new = shown;
                    }
                });
                if k % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        if band.is_on() {
            ui.separator();
            let what = if top { "Header" } else { "Footer" };
            // It shows one thing: the page number, the chapter's title, or words of the writer's own.
            let (page, chapter) = (crate::model::PAGE_FIELD, crate::model::CHAPTER_FIELD);
            let own = band.text != page && band.text != chapter;
            ui.horizontal(|ui| {
                if ui.radio(band.text == page, "Page number").clicked() {
                    new.text = page.into();
                }
                if ui.radio(band.text == chapter, "Chapter title").on_hover_text("The chapter the page is in").clicked() {
                    new.text = chapter.into();
                }
                if ui.radio(own, "Own text").clicked() && !own {
                    new.text = String::new();
                }
            });
            if own {
                let mut text = band.text.clone();
                let field = egui::TextEdit::singleline(&mut text).hint_text(format!("{what} text")).desired_width(f32::INFINITY);
                if ui.add(field).changed() {
                    new.text = text;
                }
            }
            if let Some(c) = crate::bands::accent_row(ui, band.color) {
                new.color = c;
            }
            if ui.add(egui::Button::new(format!("Remove {}", what.to_lowercase())).frame(false)).clicked() {
                new = Band::default();
            }
        }
        (new != *band).then_some(new)
    }

    /// Do what was clicked in the tools, after they are all drawn.
    fn apply_tools(&mut self, ctx: &egui::Context, mut out: Tools) {
        // Another device holds the pen (R34): only what reads, turns pages, finds, prints or
        // goes to another story.
        if !self.can_edit() {
            let file = out.file.filter(|f| !matches!(f, FileAction::Save | FileAction::SaveAs | FileAction::Revert));
            out = Tools { file, turn_to: out.turn_to, find: out.find, ..Tools::default() };
        }
        if self.boxes.selected.is_some() {
            self.format_box(ctx, &mut out);
        }
        if let Some(f) = out.font {
            self.fonts.ensure(ctx, &f, false);
            let f: Arc<str> = f.into();
            self.apply_style(ctx, |s| s.font = f.clone());
        }
        if let Some(size) = out.size {
            self.apply_style(ctx, |s| s.size = size);
        }
        if out.bold {
            let bold = !self.typing.bold;
            self.apply_style(ctx, |s| s.bold = bold);
        }
        if out.italic {
            let italic = !self.typing.italic;
            self.apply_style(ctx, |s| s.italic = italic);
        }
        if out.underline {
            let underline = !self.typing.underline;
            self.apply_style(ctx, |s| s.underline = underline);
        }
        if let Some(color) = out.color {
            self.apply_style(ctx, |s| s.color = color);
        }
        if let Some(highlight) = out.highlight {
            self.apply_style(ctx, |s| s.highlight = highlight);
        }
        if out.brush {
            self.toggle_brush();
        }
        match out.para {
            Some(ParaChange::Align(a)) => self.set_para(ctx, |p| p.align = a),
            Some(ParaChange::Spacing(s)) => self.set_para(ctx, |p| p.spacing = s),
            Some(ParaChange::SpaceBefore(pts)) => self.set_para_with_size(ctx, |p, base| p.set_space_before(pts, base)),
            Some(ParaChange::SpaceAfter(pts)) => self.set_para(ctx, |p| p.set_space_after(pts)),
            Some(ParaChange::List(kind)) => self.set_list(ctx, kind),
            Some(ParaChange::Indent(delta)) => self.indent_list(ctx, delta),
            Some(ParaChange::Kind(kind)) => {
                self.set_para(ctx, |p| p.set_kind(kind));
                if kind == ParaKind::ChapterTitle {
                    self.maybe_lift_title(ctx);
                }
            }
            None => {}
        }
        if out.custom_spacing {
            let term = self.doc.para_term_at(self.caret);
            let attrs = term.para;
            self.custom_spacing = Some(CustomSpacing::from_para(attrs.spacing, attrs.effective_space_before(term.size), attrs.space_after));
        }
        if let Some(setup) = out.setup {
            self.set_setup(ctx, setup);
        }
        match out.numbering {
            Some((page, Some(n))) => self.doc.set_numbering(page, n),
            Some((page, None)) => self.doc.clear_numbering(page),
            None => {}
        }
        if let Some(page) = out.turn_to {
            self.turn_to(ctx, page, false);
        }
        if out.add_note {
            self.add_note(ctx);
        }
        if out.find {
            self.open_search();
        }
        if let Some(redo) = out.history {
            self.step_history(ctx, redo);
        }
        match out.insert {
            Some(InsertAction::Picture) => {
                let dialog = crate::platform::Dialog::new().add_filter("Pictures", &["png", "jpg", "jpeg"]);
                self.ask_path(ctx, crate::fileio::DialogFor::Picture, dialog);
            }
            Some(InsertAction::TextBox(look)) => self.insert_text_box(ctx, look),
            Some(InsertAction::Band(top, band)) => self.set_band(top, band),
            Some(InsertAction::PageBreak) => self.insert_page_break(ctx),
            Some(InsertAction::Markdown) => self.paste_markdown(ctx),
            None => {}
        }
        match out.file {
            Some(FileAction::Open) => self.open(ctx),
            Some(FileAction::Save) => self.save(ctx, false),
            Some(FileAction::SaveAs) => self.save(ctx, true),
            Some(FileAction::ExportDocx) => self.export_docx(ctx),
            Some(FileAction::Print) => self.open_print(ctx),
            Some(FileAction::Versions) => self.open_versions(),
            Some(FileAction::Revert) => self.drop_changes(ctx),
            Some(FileAction::Info) => self.open_info(),
            Some(FileAction::New) => self.new_story(ctx),
            Some(FileAction::Close) => self.close_story(ctx),
            Some(FileAction::Online) => self.cloud.open = true,
            #[cfg(target_arch = "wasm32")]
            Some(FileAction::Download) => self.download_story(),
            #[cfg(not(target_arch = "wasm32"))]
            Some(FileAction::Download) => {}
            None => {}
        }
    }

    /// The letter tools and alignment act on the selected text box, all of its text: take them
    /// out of `out` and do them there.
    fn format_box(&mut self, ctx: &egui::Context, out: &mut Tools) {
        if let Some(f) = out.font.take() {
            self.fonts.ensure(ctx, &f, false);
            self.edit_selected_box(|b| b.style.font = f.into());
        }
        let toggles = [std::mem::take(&mut out.bold), std::mem::take(&mut out.italic), std::mem::take(&mut out.underline)];
        let size = out.size.take();
        let color = out.color.take();
        let highlight = out.highlight.take();
        let align = match out.para {
            Some(ParaChange::Align(a)) => {
                out.para = None;
                Some(a)
            }
            _ => None,
        };
        if size.is_none() && color.is_none() && highlight.is_none() && align.is_none() && !toggles.contains(&true) {
            return;
        }
        self.edit_selected_box(|b: &mut TextBox| {
            let st = &mut b.style;
            st.size = size.unwrap_or(st.size);
            st.color = color.unwrap_or(st.color);
            st.highlight = highlight.unwrap_or(st.highlight);
            st.para.align = align.unwrap_or(st.para.align);
            st.bold ^= toggles[0];
            st.italic ^= toggles[1];
            st.underline ^= toggles[2];
        });
    }

    /// The Page menu: new page settings, if they were changed.
    fn page_menu(&mut self, ui: &mut egui::Ui, out: &mut Tools) -> Option<crate::model::PageSetup> {
        let mut setup = self.doc.setup.clone();
        let mut look = self.appearance;
        let mut theme = self.themes.theme;
        let mut asked = None;
        egui::containers::menu::MenuButton::new("Page")
            .config(
                egui::containers::menu::MenuConfig::new()
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
            )
            .ui(ui, |ui| {
                ui.set_min_width(250.0);
                ui.horizontal(|ui| {
                    ui.label("View");
                    ui.selectable_value(&mut look, Appearance::Book, "Book").on_hover_text("Pages turn over like a book's");
                    ui.selectable_value(&mut look, Appearance::Paperstack, "Paperstack").on_hover_text("Pages slide onto a stack");
                });
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    let yours = Yours {
                        entries: &self.themes.own.entries,
                        thumbs: &self.workshop.thumbs,
                        chosen: self.themes.own_id.as_deref(),
                        importing: self.workshop.importing(),
                    };
                    let name = theme_button(&if theme == Theme::Own { self.themes.name() } else { theme.name().to_owned() });
                    if let Some(Some(a)) = ui.menu_button(name, |ui| theme_gallery(ui, &mut theme, &yours)).inner {
                        asked = Some(a);
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Orientation");
                    ui.selectable_value(&mut setup.orientation, Orientation::Portrait, "Portrait");
                    ui.selectable_value(&mut setup.orientation, Orientation::Landscape, "Landscape");
                });
                ui.horizontal(|ui| {
                    ui.label("Paper");
                    for (name, w, h) in [("A4", 595.0, 842.0), ("Letter", 612.0, 792.0)] {
                        let on = (setup.paper_w - w).abs() < 1.0 && (setup.paper_h - h).abs() < 1.0;
                        if ui.selectable_label(on, name).clicked() {
                            setup.paper_w = w;
                            setup.paper_h = h;
                        }
                    }
                });
                ui.separator();
                let cm = |ui: &mut egui::Ui, label: &str, v: &mut f32| {
                    ui.label(label);
                    let mut x = *v / CM;
                    let drag = egui::DragValue::new(&mut x).range(0.0..=12.0).speed(0.02).max_decimals(2).suffix(" cm");
                    if ui.add(drag).changed() {
                        *v = x * CM;
                    }
                };
                egui::Grid::new("margins").num_columns(4).show(ui, |ui| {
                    cm(ui, "Top", &mut setup.margin_top);
                    cm(ui, "Bottom", &mut setup.margin_bottom);
                    ui.end_row();
                    cm(ui, "Left", &mut setup.margin_left);
                    cm(ui, "Right", &mut setup.margin_right);
                    ui.end_row();
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Chapter initials");
                    let tip = "The first letter of each chapter, enlarged to sink into its first lines";
                    ui.selectable_value(&mut setup.drop_cap_lines, 0, "Off").on_hover_text(tip);
                    ui.selectable_value(&mut setup.drop_cap_lines, 2, "2 lines").on_hover_text(tip);
                    ui.selectable_value(&mut setup.drop_cap_lines, 3, "3 lines").on_hover_text(tip);
                });
                ui.checkbox(&mut setup.contents, "Contents pages")
                    .on_hover_text("Pages before the story listing the chapter titles and their pages. Mark titles with Chapter in the style menu.");
                ui.separator();
                ui.menu_button("Page numbers", |ui| self.numbers_menu(ui, out));
            });
        self.themes.choose(ui.ctx(), theme);
        if let Some(asked) = asked {
            self.theme_asked(ui.ctx(), asked);
        }
        if look != self.appearance {
            self.appearance = look;
            // Whatever was moving finishes the new way.
            (self.held, self.batch) = (0.0, None);
        }
        (setup != self.doc.setup).then_some(setup)
    }

    /// Page numbers, as the page shown has them: shown or not, its number (a new one starts the
    /// count again from it), figures or roman; then every page where that changes. All of it holds
    /// from the page shown until the next change (the contents' numbering, on a contents page).
    fn numbers_menu(&self, ui: &mut egui::Ui, out: &mut Tools) {
        ui.set_min_width(270.0);
        let page = self.target.min(self.last());
        let contents = self.doc.spans[page].contents.is_some();
        let now = self.doc.numbering_on(page);
        let number = self.doc.page_number(page);
        let dim = |t: &str| egui::RichText::new(t).size(12.0).color(pal().text_dim);

        // Without a header or footer showing it, no number is seen at all: say so first.
        let shown = [&self.doc.setup.header, &self.doc.setup.footer].iter().any(|b| b.is_on() && b.text.contains(PAGE_FIELD));
        if !shown {
            ui.label(dim("No header or footer shows the page number yet."));
            if ui.button("Add page numbers at the bottom").clicked() {
                out.insert = Some(InsertAction::Band(false, Band::page_numbers()));
            }
            ui.separator();
        }

        ui.label(dim(&if contents { "The contents pages".to_owned() } else { format!("Page {}", page + 1) }));
        let mut new = now;
        let mut on = now.counting != Counting::Off;
        if ui.checkbox(&mut on, "Show page numbers").clicked() {
            new.counting = if on { Counting::On } else { Counting::Off };
        }
        // A number of its own starts the count again here, and shows it.
        ui.horizontal(|ui| {
            ui.label("Number");
            let mut k = number.count;
            let roman = now.figures == Figures::Roman;
            let field = egui::DragValue::new(&mut k)
                .range(1..=9999)
                .speed(0.1)
                .custom_formatter(move |v, _| if roman { crate::numbers::roman(v as u32) } else { (v as u32).to_string() })
                .custom_parser(|t| crate::numbers::parse(t).map(f64::from));
            let resp = ui.add(field).on_hover_text("Change it to start counting again from here");
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::DragValue, true, "Page number"));
            if resp.changed() && (k != number.count || now.counting == Counting::Off) {
                new.counting = Counting::From(k);
            }
            ui.add_space(8.0);
            ui.selectable_value(&mut new.figures, Figures::Arabic, "1, 2, 3");
            ui.selectable_value(&mut new.figures, Figures::Roman, "i, ii, iii");
        });
        ui.label(dim("From this page until the next change."));
        if new != now {
            out.numbering = Some((page, Some(new)));
        }

        let changes = self.doc.numbering_changes();
        if changes.is_empty() {
            return;
        }
        ui.separator();
        ui.label(dim("Changes"));
        let numbers = self.doc.page_numbers();
        for (at, n) in changes {
            let first = numbers.get(at).map_or(String::new(), |p| p.text());
            let what = match n.counting {
                Counting::Off => "hidden".to_owned(),
                Counting::From(_) => format!("starts again at {first}"),
                Counting::On if numbers.get(at).is_some_and(|p| p.figures == Figures::Roman) => format!("{first}, in roman"),
                Counting::On => format!("{first}, shown again"),
            };
            let place = if self.doc.spans[at].contents.is_some() { "Contents".to_owned() } else { format!("Page {}", at + 1) };
            ui.horizontal(|ui| {
                let go = ui.add(egui::Button::new(format!("{place}: {what}")).frame(false));
                if go.on_hover_text(format!("Turn to {}", place.to_lowercase())).clicked() {
                    out.turn_to = Some(at);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The font has no ✕, so the cross is drawn.
                    let undo = ui.add(egui::Button::new("").min_size(vec2(18.0, 18.0)));
                    let ink = if undo.hovered() { pal().text_hot } else { pal().text_dim };
                    let (c, d) = (undo.rect.center(), 3.5);
                    ui.painter().line_segment([c - vec2(d, d), c + vec2(d, d)], Stroke::new(1.4, ink));
                    ui.painter().line_segment([c + vec2(-d, d), c + vec2(d, -d)], Stroke::new(1.4, ink));
                    let undo = undo.on_hover_text(format!("{place}: count on as before"));
                    undo.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Undo {place}")));
                    if undo.clicked() {
                        out.numbering = Some((at, None));
                    }
                });
            });
        }
    }

    pub fn scrollbar(&mut self, ui: &mut egui::Ui, r: Rect) {
        let n = self.doc.pages();
        let cy = r.center().y;

        // From the right: Scratchpad, Fit, the zoom, New page; the page count at the left, the track
        // between. When the bar is short, the page count goes first, then New page shrinks to "+",
        // then the track goes, then the zoom, Scratchpad, "+" and Fit, so nothing is drawn over
        // anything or past the bar however narrow the window is, and the track takes the room
        // left over rather than leaving it empty.
        let label_w = 92.0;
        let zoom_w = 68.0;
        let track_min = 60.0 + 20.0;
        let tools_w = |new_w: f32, zoom: bool| 100.0 + 8.0 + 48.0 + if zoom { zoom_w } else { 8.0 } + new_w;
        let show_label = r.width() >= label_w + 8.0 + track_min + tools_w(104.0, true);
        let new_w = if r.width() >= track_min + tools_w(104.0, true) { 104.0 } else { 30.0 };
        let show_track = r.width() >= track_min + tools_w(new_w, true);
        let show_zoom = r.width() >= tools_w(new_w, true);
        let show_scratch = r.width() >= tools_w(30.0, false);
        let show_new = r.width() >= 48.0 + 8.0 + 30.0;
        let show_fit = r.width() >= 48.0;
        if show_label {
            ui.painter().text(
                pos2(r.left(), cy),
                egui::Align2::LEFT_CENTER,
                format!("Page {} of {}", self.scrub_page().filter(|_| self.appearance == Appearance::Paperstack).unwrap_or(self.pos.round() as usize) + 1, n),
                FontId::proportional(13.0),
                pal().text_dim,
            );
        }
        let scratch_btn = Rect::from_min_max(pos2(r.right() - 100.0, cy - 15.0), pos2(r.right(), cy + 15.0));
        let fit_right = if show_scratch { scratch_btn.left() - 8.0 } else { r.right() };
        let fit_btn = Rect::from_min_max(pos2(fit_right - 48.0, cy - 15.0), pos2(fit_right, cy + 15.0));
        let new_right = fit_btn.left() - if show_zoom { zoom_w } else { 8.0 };
        let btn = Rect::from_min_max(pos2(new_right - new_w, cy - 15.0), pos2(new_right, cy + 15.0));
        let new_page = if new_w > 30.0 { egui::Button::new("+ New page") } else { egui::Button::new("+") };
        if show_new && ui.put(btn, new_page).on_hover_text("New page").clicked() {
            let cur = self.target;
            let ctx = ui.ctx().clone();
            self.insert_page_after(&ctx, cur);
        }
        // With the view's other controls: it is beside the pages, not on them.
        let scratch_tip = "Plain notes on the right, beside the pages, saved with the document";
        let scratch = egui::Button::new("Scratchpad").selected(self.scratchpad_open);
        if show_scratch && ui.put(scratch_btn, scratch).on_hover_text(scratch_tip).clicked() {
            self.toggle_scratchpad();
        }

        let fit_tip = "Show the full page (Ctrl+0). Ctrl+drag moves the page.";
        if show_fit && ui.put(fit_btn, egui::Button::new("Fit").selected(self.fit)).on_hover_text(fit_tip).clicked() {
            self.fit = true;
            self.fit_settling = true;
        }
        if show_zoom {
            ui.painter().text(
                pos2(fit_btn.left() - 8.0, cy),
                egui::Align2::RIGHT_CENTER,
                format!("{:.0}%", self.zoom * 100.0),
                FontId::proportional(13.0),
                pal().text_dim,
            );
        }

        // Its reach for the pointer stays clear of the grip.
        let track_left = if show_label { r.left() + label_w + 8.0 } else { r.left() + 6.0 };
        let track = Rect::from_min_max(pos2(track_left, cy - 4.0), pos2(btn.left() - 20.0, cy + 4.0));
        if show_track {
            self.page_track(ui, track, false);
        }
    }

    /// The page bar lying on a phone: the page count, the track, then New page ("+"), Fit and the
    /// scratchpad (a pad). No zoom: two fingers set it, and Fit takes it back. Short of room the
    /// track goes first, then the count, the scratchpad and "+"; without the track what is left
    /// stands together in the middle, so no room is left empty on one side.
    fn phone_scrollbar(&mut self, ui: &mut egui::Ui, r: Rect) {
        const GAP: f32 = 8.0;
        // A little clear of the grip, the count being its neighbour.
        let r = Rect::from_min_max(r.min + vec2(4.0, 0.0), r.max);
        let n = self.doc.pages();
        let cy = r.center().y;
        let page = self.scrub_page().filter(|_| self.appearance == Appearance::Paperstack).unwrap_or(self.pos.round() as usize) + 1;
        let font = FontId::proportional(13.0);
        // Room for the widest count there can be, so nothing moves as the pages turn.
        let label_w = ui.painter().layout_no_wrap(format!("{n} / {n}"), font.clone(), pal().text_dim).size().x;
        let show_fit = r.width() >= 48.0;
        let show_new = r.width() >= 48.0 + GAP + 30.0;
        let show_scratch = r.width() >= 48.0 + 2.0 * (GAP + 30.0);
        let tools_w = if show_fit { 48.0 } else { 0.0 } + if show_new { GAP + 30.0 } else { 0.0 } + if show_scratch { GAP + 30.0 } else { 0.0 };
        let show_label = r.width() >= label_w + 16.0 + tools_w && show_scratch;
        let show_track = r.width() >= label_w + 12.0 + 60.0 + 16.0 + tools_w && show_label;
        let label_room = if show_label { label_w + 16.0 } else { 0.0 };
        let mut x = if show_track { r.right() - tools_w } else { r.center().x - (label_room + tools_w) / 2.0 + label_room };
        if show_label {
            let left = if show_track { r.left() } else { x - label_room };
            ui.painter().text(pos2(left, cy), egui::Align2::LEFT_CENTER, format!("{page} / {n}"), font, pal().text_dim);
        }
        if show_track {
            let track = Rect::from_min_max(pos2(r.left() + label_w + 12.0, cy - 4.0), pos2(x - 16.0, cy + 4.0));
            self.page_track(ui, track, false);
        }
        let mut next = |w: f32| {
            let b = Rect::from_min_max(pos2(x, cy - 15.0), pos2(x + w, cy + 15.0));
            x += w + GAP;
            b
        };
        if show_new && ui.put(next(30.0), egui::Button::new("+")).on_hover_text("New page").clicked() {
            let cur = self.target;
            let ctx = ui.ctx().clone();
            self.insert_page_after(&ctx, cur);
        }
        let fit_tip = "Show the full page (Ctrl+0). Ctrl+drag moves the page.";
        if show_fit && ui.put(next(48.0), egui::Button::new("Fit").selected(self.fit)).on_hover_text(fit_tip).clicked() {
            self.fit = true;
            self.fit_settling = true;
        }
        if show_scratch {
            let tip = "Scratchpad: plain notes beside the pages, saved with the document";
            let open = self.scratchpad_open;
            let resp = ui.scope_builder(UiBuilder::new().max_rect(next(30.0)), |ui| icon_button(ui, Icon::Pad, open, tip)).inner;
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Scratchpad"));
            if resp.clicked() {
                self.toggle_scratchpad();
            }
        }
    }

    /// While the writer writes on a phone, the page bar holds the look of the letters and the
    /// paragraph instead: bold, italic, underline, alignment, lists and Chapter, just above the
    /// keyboard, where the thumbs are. In the middle of the dock, sliding sideways when it is too
    /// short for them. Put away, the keyboard takes it with it, and the page bar is back.
    fn phone_strip(&mut self, ui: &mut egui::Ui, r: Rect) {
        if r.width() < 60.0 {
            return;
        }
        let ctx = ui.ctx().clone();
        let mut tools = Tools::default();
        // Following another device (R34), they are greyed, as in the toolbar.
        let can = self.can_edit();
        let style = self.tool_style();
        let wide = Id::new("phone_strip_w");
        let was = ui.data(|d| d.get_temp::<f32>(wide)).unwrap_or(r.width());
        let row = Rect::from_center_size(r.center(), vec2(r.width(), 30.0));
        let width = ui.scope_builder(UiBuilder::new().max_rect(row), |ui| {
            let scroll = egui::ScrollArea::horizontal().id_salt("phone_strip");
            scroll.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(((row.width() - was) / 2.0).max(0.0));
                    ui.add_enabled_ui(can, |ui| {
                        ui.horizontal(|ui| {
                            // As tight as the toolbar, the two groups a little apart: at 360 points,
                            // a usual phone, they all fit.
                            ui.spacing_mut().item_spacing.x = TOOL_GAP;
                            ui.scope(|ui| Self::letter_toggles(ui, &style, &mut tools));
                            ui.add_space(4.0);
                            ui.scope(|ui| self.paragraph_tools(ui, &mut tools));
                        }).response.rect.width()
                    }).inner
                }).inner
            }).inner
        }).inner;
        // Measured this frame, used the next; a changed width asks for one more frame.
        if (width - was).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(wide, width));
            ctx.request_repaint();
        }
        self.apply_tools(&ctx, tools);
    }

    /// The page bar standing at a side of the window. From the foot up: the scratchpad (as a pad,
    /// not its name), Fit, the zoom, New page (as "+"), then the track, the page number at the top.
    /// When the bar is short the number goes first, then the track, the zoom, the scratchpad and
    /// "+", as in the bar lying down.
    fn standing_scrollbar(&mut self, ui: &mut egui::Ui, r: Rect) {
        let n = self.doc.pages();
        let cx = r.center().x;
        let label_h = 34.0;
        let zoom_h = 30.0;
        let track_min = 60.0 + 20.0;
        let tools_h = |zoom: bool| 30.0 + 8.0 + 30.0 + if zoom { zoom_h } else { 8.0 } + 30.0;
        let show_label = r.height() >= label_h + track_min + tools_h(true);
        let show_track = r.height() >= track_min + tools_h(true);
        let show_zoom = r.height() >= tools_h(true);
        let show_scratch = r.height() >= tools_h(false);
        let show_new = r.height() >= 30.0 + 8.0 + 30.0;
        let show_fit = r.height() >= 30.0;
        // A button `w` wide whose foot is at `bottom`.
        let at = |bottom: f32, w: f32| Rect::from_min_max(pos2(cx - w / 2.0, bottom - 30.0), pos2(cx + w / 2.0, bottom));
        let scratch_btn = at(r.bottom(), 30.0);
        let fit_btn = at(if show_scratch { scratch_btn.top() - 8.0 } else { r.bottom() }, 40.0);
        let btn = at(fit_btn.top() - if show_zoom { zoom_h } else { 8.0 }, 30.0);

        if show_label {
            let page = self.scrub_page().filter(|_| self.appearance == Appearance::Paperstack).unwrap_or(self.pos.round() as usize) + 1;
            let p = ui.painter();
            p.text(pos2(cx, r.top() + 7.0), egui::Align2::CENTER_CENTER, page.to_string(), FontId::proportional(13.0), pal().text_dim);
            p.text(pos2(cx, r.top() + 22.0), egui::Align2::CENTER_CENTER, format!("of {n}"), FontId::proportional(11.0), pal().text_dim);
        }
        if show_new && ui.put(btn, egui::Button::new("+")).on_hover_text("New page").clicked() {
            let cur = self.target;
            let ctx = ui.ctx().clone();
            self.insert_page_after(&ctx, cur);
        }
        if show_scratch {
            let tip = "Scratchpad: plain notes beside the pages, saved with the document";
            let open = self.scratchpad_open;
            let resp = ui.scope_builder(UiBuilder::new().max_rect(scratch_btn), |ui| icon_button(ui, Icon::Pad, open, tip)).inner;
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Scratchpad"));
            if resp.clicked() {
                self.toggle_scratchpad();
            }
        }
        let fit_tip = "Show the full page (Ctrl+0). Ctrl+drag moves the page.";
        if show_fit && ui.put(fit_btn, egui::Button::new("Fit").selected(self.fit)).on_hover_text(fit_tip).clicked() {
            self.fit = true;
            self.fit_settling = true;
        }
        if show_zoom {
            let zoom = format!("{:.0}%", self.zoom * 100.0);
            ui.painter().text(pos2(cx, fit_btn.top() - zoom_h / 2.0), egui::Align2::CENTER_CENTER, zoom, FontId::proportional(13.0), pal().text_dim);
        }
        let track_top = if show_label { r.top() + label_h } else { r.top() + 6.0 };
        let track = Rect::from_min_max(pos2(cx - 4.0, track_top), pos2(cx + 4.0, btn.top() - 20.0));
        if show_track {
            self.page_track(ui, track, true);
        }
    }

    /// The scrollbar's track and thumb, lying (left to right) or `standing` (top to bottom).
    fn page_track(&mut self, ui: &mut egui::Ui, track: Rect, standing: bool) {
        let n = self.doc.pages();
        let (start, len) = if standing { (track.top(), track.height()) } else { (track.left(), track.width()) };
        // The point `s` along the track, on its middle line.
        let along = |s: f32| if standing { pos2(track.center().x, s) } else { pos2(s, track.center().y) };
        ui.painter().rect_filled(track, 4.0, pal().field);
        // Pages sliding in count only as they arrive, and a page sliding out until it is gone, so
        // the thumb glides instead of jumping when pages come and go. A page added in this very
        // frame (New page is in this bar, drawn after `frame` starts a page sliding in) is arriving
        // already: the thumb jumped back for a frame, then on.
        let added = n > self.seen_pages && self.target == self.seen_target + 1;
        let arriving = if self.slide_in.is_some() || added { (self.target as f32 - self.pos).max(0.0) } else { 0.0 };
        let going = self.slide_out.map_or(0.0, |s| 1.0 - s);
        let last = (n - 1) as f32 - arriving + going;
        let thumb_w = (len / (last + 1.0)).clamp(40.0, len);
        let travel = len - thumb_w;
        if last > 0.0 && n <= 80 {
            for k in 0..=last.floor() as usize {
                let s = start + thumb_w / 2.0 + travel * k as f32 / last;
                ui.painter().circle_filled(along(s), 1.3, pal().text.gamma_multiply(0.18));
            }
        }

        // Dragging (or pressing) slides the pages half out one by one, following the thumb: right,
        // off the page; left, out of the pile behind. Letting go moves them all there together.
        // A book turns its pages along with the thumb instead.
        let reach = if standing { vec2(12.0, 6.0) } else { vec2(6.0, 12.0) };
        let resp = ui.interact(track.expand2(reach), Id::new("scroll"), Sense::click_and_drag());
        self.last_track = (along(start + thumb_w / 2.0), along(start + len - thumb_w / 2.0));
        let mut f = if last > 0.0 { (self.pos + going) / last } else { 0.0 };
        if n > 1 && (resp.dragged() || resp.drag_started() || resp.is_pointer_button_down_on()) {
            if let Some(p) = resp.interact_pointer_pos() {
                let p = if standing { p.y } else { p.x };
                f = ((p - start - thumb_w / 2.0) / travel).clamp(0.0, 1.0);
                self.scrub_to = Some(f * (n - 1) as f32);
                if self.appearance == Appearance::Book {
                    // In a book the pages turn along with the thumb.
                    self.pos = f * (n - 1) as f32;
                    let ctx = ui.ctx().clone();
                    self.turn_to(&ctx, (self.pos.round() as usize).min(self.last()), false);
                }
            }
        } else if let Some(to) = self.scrub_page() {
            self.scrub_to = None;
            if self.appearance == Appearance::Paperstack {
                let ctx = ui.ctx().clone();
                self.let_go_to(&ctx, to);
                // Drawn where the pages now go: from where they were before, it jumped back to
                // where the drag began for the frame of letting go.
                f = if last > 0.0 { (self.pos + going) / last } else { 0.0 };
            }
        }

        let from = along(start + travel * f);
        let thumb = if standing {
            Rect::from_min_size(from - vec2(8.0, 0.0), vec2(16.0, thumb_w))
        } else {
            Rect::from_min_size(from - vec2(0.0, 8.0), vec2(thumb_w, 16.0))
        };
        let hot = resp.hovered() || self.scrub_to.is_some();
        ui.painter().rect_filled(thumb, 8.0, if hot { pal().accent } else { pal().thumb });
    }

    /// Modal dialog for setting exact line spacing and paragraph spacing (before and after, in pts).
    pub fn custom_spacing_modal(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.custom_spacing.take() else { return };
        let frame = egui::Frame::new()
            .fill(pal().dock)
            .stroke(Stroke::new(1.0, pal().dock_edge))
            .corner_radius(egui::CornerRadius::same(14))
            .inner_margin(20);
        let parse_line = |s: &str| s.trim().parse::<f32>().ok().filter(|v| v.is_finite() && (0.5..=10.0).contains(v));
        let parse_pts = |s: &str| {
            let t = s.trim();
            if t.is_empty() {
                Some(0.0)
            } else {
                t.parse::<f32>().ok().filter(|v| v.is_finite() && (0.0..=MAX_PARA_SPACE).contains(v))
            }
        };
        let mut apply = None;
        let mut cancel = false;
        let modal = egui::Modal::new(Id::new("custom_spacing_modal")).frame(frame).backdrop_color(Color32::from_black_alpha(150)).show(ctx, |ui| {
            ui.set_width(fit_width(ui.ctx(), 290.0, 24.0));
            ui.label(egui::RichText::new("Custom spacing").size(16.0).strong().color(pal().text));
            ui.add_space(12.0);

            ui.label(egui::RichText::new("Line spacing").size(12.0).color(pal().text_dim));
            let line_resp = ui.add(egui::TextEdit::singleline(&mut state.line).desired_width(110.0));
            line_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Custom line spacing"));
            if !state.focused {
                line_resp.request_focus();
                state.focused = true;
            }
            ui.add_space(10.0);

            ui.label(egui::RichText::new("Paragraph spacing (pts)").size(12.0).color(pal().text_dim));
            ui.add_space(2.0);
            let col_w = ((ui.available_width() - 12.0) / 2.0).max(80.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Before").size(11.5).color(pal().text_dim));
                    let r = ui.add(egui::TextEdit::singleline(&mut state.before).desired_width(col_w));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Space before"));
                });
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("After").size(11.5).color(pal().text_dim));
                    let r = ui.add(egui::TextEdit::singleline(&mut state.after).desired_width(col_w));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Space after"));
                });
            });

            let parsed = parse_line(&state.line).zip(parse_pts(&state.before)).zip(parse_pts(&state.after));
            if parsed.is_none() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Line: 0.5-10, paragraph: 0-200 pt").size(11.5).color(pal().text_dim));
            }
            ui.add_space(16.0);

            // Fixed-height row so the self-sizing modal does not grow every frame (R11).
            let row = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), row, |ui| {
                let can_apply = parsed.is_some();
                let go = ui.add_enabled(
                    can_apply,
                    egui::Button::new(egui::RichText::new("Apply").color(pal().on_accent).strong()).fill(pal().accent).min_size(vec2(78.0, 32.0)),
                );
                let back = ui.add(egui::Button::new("Cancel").frame(false).min_size(vec2(0.0, 32.0)));
                let enter = can_apply && !back.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                if go.clicked() || enter {
                    if let Some(((line, before), after)) = parsed {
                        apply = Some((line, before, after));
                    }
                } else if back.clicked() {
                    cancel = true;
                }
            });
        });
        if modal.should_close() {
            cancel = true;
        }
        if let Some((line, before, after)) = apply {
            self.set_para_with_size(ctx, |p, base| {
                p.spacing = line;
                p.set_space_before(before, base);
                p.set_space_after(after);
            });
        } else if !cancel {
            self.custom_spacing = Some(state);
        }
    }
}
