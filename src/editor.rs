//! The text editor: caret, selection, typing, deleting, clipboard and keyboard/mouse handling.
//! It edits the document flow directly (through `Doc::apply`); the page is only a view of it.

use eframe::egui::{self, Event, Id, Key, Modifiers, Rect, Sense, Stroke, Vec2, pos2, vec2};
use egui::output::IMEOutput;

use crate::App;
use crate::edit::{Edit, Piece};
use crate::images::{Handle, PicDrag, ResizeDrag};
use crate::layout::{Ink, PageLayout, RowRef};
use crate::model::{Align, CONTENTS_CHAR, IMAGE_CHAR, ImageData, ListKind, MAX_LIST_INDENT, PAGE_BREAK, PageSetup, ParaAttrs, ParaKind, Style, is_terminator};
use crate::theme::INK;

/// Roughly how a word processor groups characters when jumping by word.
fn char_class(c: char) -> u8 {
    if c.is_whitespace() && !is_terminator(c) {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else if is_terminator(c) {
        3
    } else {
        2
    }
}

/// How long a dragged selection held past the page's edge waits before turning another page.
const EDGE_REPEAT: f64 = 0.6;
/// How far past the writing area (in page points) a dragged selection must go to turn a page, so
/// that dragging to the last line does not turn it by overshooting a little.
const EDGE_PAST: f32 = 48.0;

/// A finger that has moved this far (in points) is swiping, not tapping.
const FINGER_STILL: f32 = 12.0;
/// Held still this long (in seconds), a finger starts a selection instead.
const FINGER_HOLD: f64 = 0.45;
/// How far a finger swipes sideways to turn a page, in points.
const FINGER_TURN: f32 = 50.0;

/// A finger on the text of the page, on a touch screen, until it shows what it is for: a tap puts
/// the caret there, held still it selects as a mouse drags, swiped sideways it turns one page,
/// and up or down it moves the page. Phones work this way, and a swipe must not select text.
pub struct Finger {
    from: egui::Pos2,
    last: egui::Pos2,
    since: f64,
    way: Option<FingerWay>,
}

#[derive(Clone, Copy, PartialEq)]
enum FingerWay {
    /// Sideways: whether it has turned its page yet.
    Turn(bool),
    Scroll,
}

/// A selection being dragged out with the mouse. Taken past the top or bottom of the writing
/// area, it turns to the page before or after: at once the first time, then again each time it
/// has been held there a while on the new page.
#[derive(Default)]
pub struct SelDrag {
    /// When the pointer went past the edge of the page shown now.
    beyond_since: Option<f64>,
    /// Whether it has turned a page since it last was inside the writing area.
    turned: bool,
}

/// What was last copied, with its formatting. The system clipboard only holds plain text, so
/// pasting that same text back in brings the formatting (and any pictures) along.
pub struct Clip {
    pub plain: String,
    pub piece: Piece,
    pub images: Vec<ImageData>,
}

impl App {
    pub fn last(&self) -> usize {
        self.doc.pages() - 1
    }

    /// The caret may sit anywhere in the text except after the final paragraph mark.
    pub(crate) fn max_caret(&self) -> usize {
        self.doc.total_chars() - 1
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn selected_text(&self) -> String {
        let (a, b) = self.selection();
        let (ba, bb) = (self.doc.char_to_byte(a), self.doc.char_to_byte(b));
        self.doc.flow.text[ba..bb].replace(PAGE_BREAK, "\n")
    }

    /// Flip to page `to`. The caret stays where it is in the text, as when scrolling in other word
    /// processors: typing or moving it brings its page back, and a click puts it on this one. Only
    /// extending the selection (Shift+Page Down) takes it along, to the page's start, if the page
    /// holds text.
    pub fn turn_to(&mut self, ctx: &egui::Context, to: usize, extend: bool) {
        if extend && self.doc.spans[to].contents.is_none() {
            self.set_caret(ctx, self.doc.spans[to].start, true);
        } else {
            self.target = to;
            ctx.request_repaint();
        }
    }

    /// Move the caret (and the selection end, if `extend`), and flip to the page it is on.
    pub fn set_caret(&mut self, ctx: &egui::Context, c: usize, extend: bool) {
        let c = c.min(self.max_caret());
        let moved = c != self.caret;
        self.caret = c;
        if !extend {
            self.anchor = c;
        }
        self.prefer_next = true;
        self.target = self.doc.page_of(c);
        self.blink_epoch = ctx.input(|i| i.time);
        if moved && !extend {
            self.typing_follows_caret();
        }
        ctx.request_repaint();
    }

    /// Typing continues in the style of the character before the caret (or after it, at a paragraph start).
    pub fn typing_follows_caret(&mut self) {
        let c = self.caret;
        let before_is_char = c > 0 && !self.doc.char_at(c - 1).is_some_and(is_terminator);
        let k = if before_is_char { c - 1 } else { c };
        if let Some(st) = self.doc.flow.styles.get(k) {
            self.typing = st.with_para(ParaAttrs::default());
            self.typing.image = 0; // typing after a picture is text, not another picture
        }
    }

    // ------------------------------------------------------------------ editing

    /// Replace the chars `a..b` by `text`, put the caret after it, keep the pages up to date.
    pub fn replace_range(&mut self, ctx: &egui::Context, a: usize, b: usize, text: &str) {
        // Page breaks are structure, not text: typed or pasted ones are dropped.
        let text: String = text.chars().filter(|&c| c != '\r' && c != PAGE_BREAK).collect();
        self.replace_raw(ctx, a, b, &text);
    }

    fn replace_raw(&mut self, ctx: &egui::Context, a: usize, b: usize, text: &str) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let max = self.max_caret();
        let (a, b) = (a.min(max), b.min(max));
        // The contents are a page setting, not text (older files had a char for them).
        let text: String = text.chars().filter(|&c| c != CONTENTS_CHAR).collect();
        if a == b && text.is_empty() {
            return;
        }
        let (ba, bb) = (self.doc.char_to_byte(a), self.doc.char_to_byte(b));
        let old = Piece { text: self.doc.flow.text[ba..bb].to_owned(), styles: self.doc.flow.styles[a..b].to_vec() };
        let line_format = self.doc.para_attrs_at(a);
        let styles = text
            .chars()
            .map(|c| if is_terminator(c) { self.typing.with_para(line_format) } else { self.typing.with_para(ParaAttrs::default()) })
            .collect();
        let typed = !text.is_empty();
        let typing = self.typing.clone();
        self.apply_replace(ctx, a, b, old, Piece { text, styles }, line_format);
        // Typing goes on in the style it was typed in. After a new line the caret is before the
        // old paragraph's mark, and taking its style lost a colour or size chosen to type with.
        if typed {
            self.typing = typing;
        }
    }

    /// Apply a replacement of `a..b`. When it removes a paragraph break without inserting one,
    /// the two paragraphs join on the second's mark; if the first still has text (or a single
    /// break went between an empty formatted paragraph and an empty plain one), carry the first's
    /// `ParaAttrs` onto that mark in the same undo step (R2).
    fn apply_replace(&mut self, ctx: &egui::Context, a: usize, b: usize, old: Piece, new: Piece, line_format: ParaAttrs) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let joins = old.text.chars().any(is_terminator) && !new.text.chars().any(is_terminator);
        let restyle = joins
            .then(|| {
                let (ps, _) = self.doc.para_start(a);
                let (term_b, _) = self.doc.term_from(b, self.doc.char_to_byte(b));
                let mark = &self.doc.flow.styles[term_b];
                let empty_join = b == a + 1 && b == term_b && new.text.is_empty() && mark.para == ParaAttrs::default();
                let keep_first = a > ps || empty_join;
                let formatted = mark.with_para(line_format);
                (keep_first && formatted != *mark).then(|| {
                    let term_after = a + new.chars() + (term_b - b);
                    (Edit::Restyle { at: term_after, old: vec![mark.clone()], new: vec![formatted] }, term_b + 1)
                })
            })
            .flatten();
        let replace = Edit::Replace { at: a, old, new };
        match restyle {
            Some((restyle, old_end)) => {
                let (dchars, dbytes) = replace.delta();
                let caret = replace.caret_after();
                self.doc.apply_group(vec![replace, restyle]);
                self.doc.paginate_after(ctx, &self.typing, a, old_end, dchars, dbytes);
                self.set_caret(ctx, caret, false);
            }
            None => self.apply_edit(ctx, replace, b),
        }
    }

    /// Apply an edit made around the caret and park the caret after it.
    pub fn apply_edit(&mut self, ctx: &egui::Context, edit: Edit, old_end: usize) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let (dchars, dbytes) = edit.delta();
        let at = match &edit {
            Edit::Replace { at, .. } | Edit::Restyle { at, .. } => *at,
        };
        let caret = edit.caret_after();
        let now = ctx.input(|i| i.time);
        self.doc.apply(edit, now);
        self.doc.paginate_after(ctx, &self.typing, at, old_end, dchars, dbytes);
        self.set_caret(ctx, caret, false);
    }

    pub fn insert_text(&mut self, ctx: &egui::Context, text: &str) {
        let (a, b) = self.selection();
        self.replace_range(ctx, a, b, text);
    }

    /// Put the selection on the clipboard, and keep its formatting for pasting it back in.
    fn copy_selection(&mut self, ctx: &egui::Context) {
        let (a, b) = self.selection();
        let plain = self.selected_text();
        let styles = self.doc.flow.styles[a..b].to_vec();
        let images = styles.iter().filter(|s| s.image != 0).filter_map(|s| self.doc.image(s.image).cloned()).collect();
        ctx.copy_text(plain.clone());
        self.clip = Some(Clip { piece: Piece { text: plain.clone(), styles }, plain, images });
    }

    /// Paste formatted if the clipboard still holds what was copied here; else with the formatting
    /// of the HTML that came with it from another program (`paste.rs`); else as plain text.
    fn paste(&mut self, ctx: &egui::Context, t: &str) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let plain: String = t.chars().filter(|&c| c != '\r').collect();
        // Taken whatever is pasted, so that it is never used for a later paste.
        let html = crate::platform::pasted_html(t);
        match self.clip.take() {
            Some(clip) if clip.plain == plain => {
                self.paste_clip(ctx, &clip);
                self.clip = Some(clip);
            }
            clip => {
                self.clip = clip;
                match html.map(|h| crate::paste::from_html(&h)).filter(|paras| !paras.is_empty()) {
                    Some(paras) => self.paste_formatted(ctx, &paras),
                    None => self.insert_text(ctx, t),
                }
            }
        }
    }

    /// Insert › Paste as Markdown: the clipboard's text is read as Markdown and pasted with its
    /// formatting. It is asked for here; the browser may first ask the writer (`tend_markdown`).
    pub fn paste_markdown(&mut self, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::platform::read_clipboard(tx, crate::platform::Waker::new(ctx));
        self.markdown = Some(rx);
        self.tend_markdown(ctx);
    }

    /// The clipboard's text for Paste as Markdown, once it comes: pasted at the caret as it is then.
    pub fn tend_markdown(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.markdown else { return };
        let text = match rx.try_recv() {
            Ok(text) => text,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        self.markdown = None;
        let paras = text.as_deref().map(crate::paste::from_markdown).unwrap_or_default();
        if paras.is_empty() {
            self.status = if text.is_some() { "- nothing to paste" } else { "- the clipboard could not be read" }.into();
            return;
        }
        self.paste_formatted(ctx, &paras);
    }

    /// Paste paragraphs read from elsewhere (`paste.rs`) in place of the selection, as one step of
    /// undo. Their letters keep their look in the font and size typing would have. A paragraph's
    /// format (chapter title, list, alignment) goes only onto a paragraph made of pasted text alone,
    /// as copied formatting does (R25): the first pasted paragraph joins the text before the caret
    /// and keeps that paragraph's format, the last joins the text after it.
    pub fn paste_formatted(&mut self, ctx: &egui::Context, paras: &[crate::paste::Para]) {
        let Some(last) = paras.last() else { return };
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let max = self.max_caret();
        let (a, b) = self.selection();
        let (a, b) = (a.min(max), b.min(max));
        let line = self.doc.para_attrs_at(a);
        let starts_line = self.doc.para_start(a).0 == a;
        let ends_line = self.doc.char_at(b).is_some_and(is_terminator);
        let (mut text, mut styles) = (String::new(), Vec::new());
        for (i, para) in paras.iter().enumerate() {
            for (run, look) in &para.runs {
                let st = para.letters(&self.typing, *look);
                text.push_str(run);
                styles.extend(std::iter::repeat_n(st, run.chars().count()));
            }
            if i + 1 < paras.len() {
                let attrs = if i == 0 && !starts_line { line } else { para.attrs(line.spacing) };
                text.push('\n');
                styles.push(para.letters(&self.typing, crate::paste::Look::default()).with_para(attrs));
            }
        }
        let (ba, bb) = (self.doc.char_to_byte(a), self.doc.char_to_byte(b));
        let old = Piece { text: self.doc.flow.text[ba..bb].to_owned(), styles: self.doc.flow.styles[a..b].to_vec() };
        let end = a + styles.len();
        let joins = paras.len() == 1 && !starts_line && old.text.chars().any(is_terminator);
        let replace = Edit::Replace { at: a, old, new: Piece { text, styles } };
        let (dchars, dbytes) = replace.delta();
        // The paragraph the last one ends is all pasted: it takes the last one's format.
        // Otherwise, a single pasted paragraph joining onto text before the caret keeps that paragraph's format.
        let restyle = if ends_line && (paras.len() > 1 || starts_line) {
            let mark = &self.doc.flow.styles[b];
            let formatted = mark.with_para(last.attrs(mark.para.spacing));
            (formatted != *mark).then(|| (Edit::Restyle { at: end, old: vec![mark.clone()], new: vec![formatted] }, b + 1))
        } else if joins {
            let (term_b, _) = self.doc.term_from(b, bb);
            let mark = &self.doc.flow.styles[term_b];
            let formatted = mark.with_para(line);
            (formatted != *mark).then(|| (Edit::Restyle { at: end + (term_b - b), old: vec![mark.clone()], new: vec![formatted] }, term_b + 1))
        } else {
            None
        };
        let old_end = match restyle {
            Some((restyle, old_end)) => {
                self.doc.apply_group(vec![replace, restyle]);
                old_end
            }
            None if a == b && end == a => return,
            None => {
                self.doc.apply(replace, ctx.input(|i| i.time));
                b
            }
        };
        self.doc.paginate_after(ctx, &self.typing, a, old_end, dchars, dbytes);
        self.set_caret(ctx, end, false);
    }

    fn paste_clip(&mut self, ctx: &egui::Context, clip: &Clip) {
        // Pasted pictures are copies with ids of their own, so each can be resized or turned alone.
        let mut ids = std::collections::HashMap::new();
        let mut next = self.doc.images.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        for img in &clip.images {
            if let std::collections::hash_map::Entry::Vacant(e) = ids.entry(img.id) {
                e.insert(next);
                self.doc.images.push(ImageData { id: next, ..img.clone() });
                next += 1;
            }
        }
        if !ids.is_empty() {
            self.ensure_textures(ctx);
        }

        let max = self.max_caret();
        let (a, b) = self.selection();
        let (a, b) = (a.min(max), b.min(max));
        let line = self.doc.para_attrs_at(a);
        let mark = self.typing.with_para(ParaAttrs { list: ListKind::None, ..line });
        let after = self.doc.char_at(b);
        let mut prev = if a == 0 { None } else { self.doc.char_at(a - 1) };
        let (mut text, mut styles) = (String::new(), Vec::new());
        let chars: Vec<char> = clip.piece.text.chars().collect();
        for (i, (&c, st)) in chars.iter().zip(&clip.piece.styles).enumerate() {
            let mut st = st.clone();
            let picture = c == IMAGE_CHAR && st.image != 0;
            if picture {
                // A picture needs a paragraph of its own.
                if prev.is_some_and(|p| !is_terminator(p)) {
                    text.push('\n');
                    styles.push(self.typing.with_para(line));
                }
                st.image = ids.get(&st.image).copied().unwrap_or(0);
            }
            text.push(c);
            styles.push(st);
            prev = Some(c);
            if picture && chars.get(i + 1).copied().or(after).is_some_and(|n| !is_terminator(n)) {
                text.push('\n');
                styles.push(mark.clone());
                prev = Some('\n');
            }
        }

        let (ba, bb) = (self.doc.char_to_byte(a), self.doc.char_to_byte(b));
        let old = Piece { text: self.doc.flow.text[ba..bb].to_owned(), styles: self.doc.flow.styles[a..b].to_vec() };
        self.apply_replace(ctx, a, b, old, Piece { text, styles }, line);
    }

    pub fn press_enter(&mut self, ctx: &egui::Context) {
        let attrs = self.doc.para_attrs_at(self.caret);
        let (ps, _) = self.doc.para_start(self.caret);
        let empty_item = attrs.list != ListKind::None
            && !self.has_selection()
            && ps == self.caret
            && self.doc.char_at(self.caret).is_some_and(is_terminator);
        let end_of_heading = attrs.is_heading()
            && !self.has_selection()
            && self.doc.char_at(self.caret).is_some_and(is_terminator);
        let in_checked = attrs.list == ListKind::Checked && !self.has_selection();
        if empty_item {
            // Enter on an empty nested list item outdents; at the top level it ends the list.
            self.set_para(ctx, |p| {
                if p.indent > 0 {
                    p.indent -= 1;
                } else {
                    p.list = ListKind::None;
                }
            });
        } else if end_of_heading {
            // The story goes on below a chapter title or heading in ordinary text.
            let at = self.caret;
            let mark = self.doc.flow.styles[at].clone();
            let new_line = Edit::insert(at, "\n", &self.typing.with_para(attrs));
            let body = Edit::Restyle { at: at + 1, old: vec![mark.clone()], new: vec![mark.with_para(ParaAttrs::default())] };
            self.doc.apply_group(vec![new_line, body]);
            self.doc.paginate_after(ctx, &self.typing, at, at + 1, 1, 1);
            self.set_caret(ctx, at + 1, false);
        } else if in_checked {
            // A new item started from a checked item begins unchecked, at the same indent.
            let at = self.caret;
            let (tc, _) = self.doc.term_from(at, self.doc.char_to_byte(at));
            let mark = self.doc.flow.styles[tc].clone();
            let unchecked = ParaAttrs { list: ListKind::Check, ..attrs };
            let new_line = Edit::insert(at, "\n", &self.typing.with_para(attrs));
            let next = Edit::Restyle { at: tc + 1, old: vec![mark.clone()], new: vec![mark.with_para(unchecked)] };
            self.doc.apply_group(vec![new_line, next]);
            self.doc.paginate_after(ctx, &self.typing, at, tc + 1, 1, 1);
            self.set_caret(ctx, at + 1, false);
        } else {
            self.insert_text(ctx, "\n");
        }
    }

    /// The selection to delete: a selected picture goes together with its paragraph mark.
    fn deletion_range(&self) -> (usize, usize) {
        self.picture_paragraph().unwrap_or_else(|| self.selection())
    }

    pub fn backspace(&mut self, ctx: &egui::Context, by_word: bool) {
        if self.has_selection() {
            let (a, b) = self.deletion_range();
            return self.replace_range(ctx, a, b, "");
        }
        let (ps, _) = self.doc.para_start(self.caret);
        if ps == self.caret && self.doc.para_attrs_at(self.caret).list != ListKind::None {
            return self.set_para(ctx, |p| {
                if p.indent > 0 {
                    p.indent -= 1;
                } else {
                    p.list = ListKind::None;
                }
            });
        }
        if self.caret == 0 {
            return;
        }
        let from = if by_word { self.word_start_before(self.caret) } else { self.caret - 1 };
        self.replace_range(ctx, from, self.caret, "");
    }

    pub fn delete_forward(&mut self, ctx: &egui::Context, by_word: bool) {
        if self.has_selection() {
            let (a, b) = self.deletion_range();
            return self.replace_range(ctx, a, b, "");
        }
        if self.caret >= self.max_caret() {
            return;
        }
        let to = if by_word { self.word_end_after(self.caret) } else { self.caret + 1 };
        self.replace_range(ctx, self.caret, to, "");
    }

    /// Insert a hard page break at the caret.
    pub fn insert_page_break(&mut self, ctx: &egui::Context) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let c = self.caret;
        let (ps, _) = self.doc.para_start(c);
        let at_end = self.doc.char_at(c).is_some_and(is_terminator);
        // A break is a paragraph of its own: at a paragraph start it goes right here, at the end of a
        // paragraph just after it, and in the middle the paragraph is split first. At the very end of
        // the document the break ends the last paragraph instead, and the (empty) final one moves to the new page.
        let (at, text) = if ps == c {
            (c, PAGE_BREAK.to_string())
        } else if at_end {
            (if c < self.max_caret() { c + 1 } else { c }, PAGE_BREAK.to_string())
        } else {
            (c, format!("\n{PAGE_BREAK}"))
        };
        self.replace_raw(ctx, at, at, &text);
    }

    /// Put pages listing the chapters before the story, or take them out. Put in, they are shown.
    pub fn set_contents(&mut self, ctx: &egui::Context, on: bool) {
        let setup = PageSetup { contents: on, ..self.doc.setup.clone() };
        self.set_setup(ctx, setup);
    }

    /// Insert an empty page after page `i`.
    pub fn insert_page_after(&mut self, ctx: &egui::Context, i: usize) {
        let end = self.doc.spans[i].end;
        let hard = self.doc.hard_end(i);
        let at_doc_end = end >= self.max_caret();
        // Between pages `i` and `i+1` we need two breaks, unless a break (or the end) is already there.
        let text: String = if hard || at_doc_end { PAGE_BREAK.to_string() } else { format!("{PAGE_BREAK}{PAGE_BREAK}") };
        let at = end.min(self.max_caret());
        let old_end = at;
        self.apply_insert_at(ctx, at, &text, old_end);
        // The caret goes to the empty page.
        let new_page = (i + 1).min(self.last());
        let start = self.doc.spans[new_page].start;
        self.set_caret(ctx, start, false);
    }

    fn apply_insert_at(&mut self, ctx: &egui::Context, at: usize, text: &str, old_end: usize) {
        let styles = text.chars().map(|_| self.typing.with_para(ParaAttrs::default())).collect();
        let edit = Edit::Replace { at, old: Piece::default(), new: Piece { text: text.to_owned(), styles } };
        self.apply_edit(ctx, edit, old_end);
    }

    // ------------------------------------------------------------------ movement

    fn word_start_before(&self, c: usize) -> usize {
        let b = self.doc.char_to_byte(c);
        let mut chars = self.doc.flow.text[..b].chars().rev().peekable();
        let mut n = 0;
        while chars.peek().is_some_and(|&ch| char_class(ch) == 0) {
            chars.next();
            n += 1;
        }
        match chars.next() {
            None => return c - n,
            Some(first) => {
                n += 1;
                let class = char_class(first);
                if class != 3 {
                    while chars.peek().is_some_and(|&ch| char_class(ch) == class) {
                        chars.next();
                        n += 1;
                    }
                }
            }
        }
        c - n
    }

    fn word_end_after(&self, c: usize) -> usize {
        let b = self.doc.char_to_byte(c);
        let mut chars = self.doc.flow.text[b..].chars().peekable();
        let mut n = 0;
        if let Some(&first) = chars.peek() {
            let class = char_class(first);
            chars.next();
            n += 1;
            if class != 3 {
                while chars.peek().is_some_and(|&ch| char_class(ch) == class) {
                    chars.next();
                    n += 1;
                }
            }
        }
        while chars.peek().is_some_and(|&ch| char_class(ch) == 0) {
            chars.next();
            n += 1;
        }
        (c + n).min(self.max_caret())
    }

    pub fn word_range_at(&self, c: usize) -> (usize, usize) {
        let c = c.min(self.max_caret());
        let b = self.doc.char_to_byte(c);
        let class_at = |ch: Option<char>| ch.map_or(3, char_class);
        let here = class_at(self.doc.flow.text[b..].chars().next());
        if here == 3 {
            return (c, c);
        }
        let back = self.doc.flow.text[..b].chars().rev().take_while(|&ch| char_class(ch) == here).count();
        let fwd = self.doc.flow.text[b..].chars().take_while(|&ch| char_class(ch) == here).count();
        (c - back, c + fwd)
    }

    /// Horizontal move by one char or word; collapses a selection to the side being moved towards.
    fn move_horizontal(&mut self, ctx: &egui::Context, forward: bool, word: bool, extend: bool) {
        self.want_x = None;
        if self.has_selection() && !extend {
            let (a, b) = self.selection();
            return self.set_caret(ctx, if forward { b } else { a }, false);
        }
        let to = match (forward, word) {
            (true, false) => (self.caret + 1).min(self.max_caret()),
            (false, false) => self.caret.saturating_sub(1),
            (true, true) => self.word_end_after(self.caret),
            (false, true) => self.word_start_before(self.caret),
        };
        self.set_caret(ctx, to, extend);
    }

    fn layout_at_scale_one(&self, ctx: &egui::Context, page: usize) -> PageLayout {
        self.doc.layout_page(ctx, page, 1.0, &[])
    }

    /// The flow position one visual row above/below the caret, keeping the horizontal position.
    fn vertical_target(&mut self, ctx: &egui::Context, up: bool) -> Option<usize> {
        let page = self.doc.page_of(self.caret);
        let layout = self.layout_at_scale_one(ctx, page);
        let start = self.doc.spans[page].start;
        let local = self.caret - start;
        let here = layout.row_of(local, self.prefer_next)?;
        let x = match self.want_x {
            Some(x) => x,
            None => layout.caret_rect(local, self.prefer_next).left(),
        };
        self.want_x = Some(x);
        let rows = layout.rows();
        let idx = rows.iter().position(|r| r.para == here.para && r.start == here.start)?;
        // Rows side by side (a drop cap and the line beside it) are one line to move over.
        let level = |a: &RowRef, b: &RowRef| (a.top - b.top).abs() < 0.5;
        let next = if up {
            rows[..idx].iter().rposition(|r| r.top < here.top && !level(r, &here))
        } else {
            rows[idx + 1..].iter().position(|r| r.top > here.top && !level(r, &here)).map(|k| idx + 1 + k)
        };
        let (target_layout, target_start, rows, row) = if let Some(k) = next {
            let row = rows[k];
            (layout, start, rows, row)
        } else if up && page > 0 {
            let l = self.layout_at_scale_one(ctx, page - 1);
            let rows = l.rows();
            let r = *rows.last()?;
            (l, self.doc.spans[page - 1].start, rows, r)
        } else if !up && page < self.last() {
            let l = self.layout_at_scale_one(ctx, page + 1);
            let rows = l.rows();
            let r = *rows.first()?;
            (l, self.doc.spans[page + 1].start, rows, r)
        } else {
            return None;
        };
        let line: Vec<&RowRef> = rows.iter().filter(|r| level(r, &row)).collect();
        let mid = row.top + line.iter().map(|r| r.height).fold(row.height, f32::min) / 2.0;
        let hit = target_layout.hit(vec2(x, mid));
        let row = line.into_iter().find(|r| (r.start..=r.end).contains(&hit)).copied().unwrap_or(row);
        let p = &target_layout.paras[row.para];
        let mut local = hit.clamp(row.start, row.end);
        let last_row_of_piece = p.end == row.end;
        if local == row.end && !last_row_of_piece {
            local = local.saturating_sub(1).max(row.start);
        }
        Some(target_start + local)
    }

    fn move_vertical(&mut self, ctx: &egui::Context, up: bool, extend: bool) {
        let want = self.want_x;
        match self.vertical_target(ctx, up) {
            Some(to) => {
                self.set_caret(ctx, to, extend);
                self.want_x = want.or(self.want_x);
            }
            None => {
                let edge = if up { 0 } else { self.max_caret() };
                self.set_caret(ctx, edge, extend);
                self.want_x = None;
            }
        }
    }

    fn home_end(&mut self, ctx: &egui::Context, end: bool, whole_doc: bool, extend: bool) {
        self.want_x = None;
        if whole_doc {
            return self.set_caret(ctx, if end { self.max_caret() } else { 0 }, extend);
        }
        let page = self.doc.page_of(self.caret);
        let layout = self.layout_at_scale_one(ctx, page);
        let start = self.doc.spans[page].start;
        if let Some(row) = layout.row_of(self.caret - start, self.prefer_next) {
            self.set_caret(ctx, start + if end { row.end } else { row.start }, extend);
            self.prefer_next = !end;
        }
    }

    pub fn select_all(&mut self, ctx: &egui::Context) {
        self.anchor = 0;
        self.set_caret(ctx, self.max_caret(), true);
    }

    // ------------------------------------------------------------------ input

    /// Handle this frame's typing, keys and clipboard events.
    pub fn process_input(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return; // the search box, a note or a number field has the keyboard
        }
        let mut events = ctx.input(|i| i.events.clone());
        // Another device holds the pen (R34): reading, moving, selecting and copying only.
        if !self.can_edit() {
            events.retain(reads_only);
        }
        for e in events {
            match e {
                Event::Text(t) => {
                    self.boxes = Default::default();
                    self.insert_text(ctx, &t);
                }
                Event::Ime(egui::ImeEvent::Commit(t)) => self.insert_text(ctx, &t),
                Event::Paste(t) => self.paste(ctx, &t),
                Event::Copy => {
                    if self.has_selection() {
                        self.copy_selection(ctx);
                    }
                }
                Event::Cut => {
                    if self.has_selection() {
                        self.copy_selection(ctx);
                        let (a, b) = self.selection();
                        self.replace_range(ctx, a, b, "");
                    }
                }
                Event::Key { key, pressed: true, modifiers, .. } => self.handle_key(ctx, key, modifiers),
                _ => {}
            }
        }
    }

    /// Keys are handled in the order they arrived, together with typing, so that e.g. pressing a
    /// formatting shortcut right after Enter formats the new paragraph.
    fn handle_key(&mut self, ctx: &egui::Context, key: Key, m: Modifiers) {
        if self.box_key(key, m) {
            return;
        }
        let (word, shift) = (m.command || m.ctrl, m.shift);
        if m.alt && !m.command && matches!(key, Key::ArrowUp | Key::ArrowDown) && self.picture_paragraph().is_some() {
            return self.nudge_picture(ctx, key == Key::ArrowUp);
        }
        if m.command {
            match key {
                Key::Z => return self.step_history(ctx, shift),
                Key::Y => return self.step_history(ctx, true),
                Key::Enter => return self.insert_page_break(ctx),
                Key::N if m.alt => return self.add_note(ctx),
                Key::P if shift && self.claude => return self.toggle_pen(),
                Key::L if shift => return self.set_list(ctx, ListKind::Bullet),
                Key::Num0 if m.alt => return self.set_para(ctx, |p| p.set_kind(ParaKind::Body)),
                Key::Num1 if m.alt => return self.set_para(ctx, |p| p.set_kind(ParaKind::Heading)),
                Key::Num2 if m.alt => return self.set_para(ctx, |p| p.set_kind(ParaKind::Subheading)),
                Key::Num3 if m.alt => return self.set_para(ctx, |p| p.set_kind(ParaKind::Heading3)),
                Key::L => return self.set_para(ctx, |p| p.align = Align::Left),
                Key::E => return self.set_para(ctx, |p| p.align = Align::Center),
                Key::R => return self.set_para(ctx, |p| p.align = Align::Right),
                Key::J => return self.set_para(ctx, |p| p.align = Align::Justify),
                Key::B => {
                    let on = !self.typing.bold;
                    return self.apply_style(ctx, |s| s.bold = on);
                }
                Key::I => {
                    let on = !self.typing.italic;
                    return self.apply_style(ctx, |s| s.italic = on);
                }
                Key::U => {
                    let on = !self.typing.underline;
                    return self.apply_style(ctx, |s| s.underline = on);
                }
                _ => {}
            }
        }
        match key {
            Key::Escape if self.brush.is_some() => self.brush = None,
            Key::Escape if self.pen && self.lasso.is_none() => self.toggle_pen(),
            Key::PageDown | Key::PageUp => {
                // Jump to the start of the next / previous page.
                let page = self.target;
                let to = if key == Key::PageDown { (page + 1).min(self.last()) } else { page.saturating_sub(1) };
                self.turn_to(ctx, to, shift);
            }
            Key::ArrowLeft => self.move_horizontal(ctx, false, word, shift),
            Key::ArrowRight => self.move_horizontal(ctx, true, word, shift),
            Key::ArrowUp => self.move_vertical(ctx, true, shift),
            Key::ArrowDown => self.move_vertical(ctx, false, shift),
            Key::Home => self.home_end(ctx, false, word, shift),
            Key::End => self.home_end(ctx, true, word, shift),
            Key::Backspace => self.backspace(ctx, word),
            Key::Delete => self.delete_forward(ctx, word),
            Key::Enter if !m.command => self.press_enter(ctx),
            Key::Tab if !m.command => {
                let (a, b) = self.selection();
                let at_start = self.doc.para_start(a).0 == a;
                let multi_para = self.doc.para_start(a).0 != self.doc.para_start(b).0;
                let in_list = self.doc.para_attrs_at(a).list != ListKind::None
                    || (a < b && self.doc.para_attrs_at(b).list != ListKind::None);
                if shift && in_list {
                    self.indent_list(ctx, -1);
                } else if !shift && in_list && (at_start || multi_para) {
                    self.indent_list(ctx, 1);
                } else if !shift {
                    self.insert_text(ctx, "\t");
                }
                // The tab is the story's: egui would also move the keyboard to the next widget,
                // which then took the next keys (the caret stood still until one got through).
                ctx.memory_mut(|mem| mem.move_focus(egui::FocusDirection::None));
            }
            Key::A if m.command => self.select_all(ctx),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ formatting

    /// Set a character style property on the selection (if any) and on what is typed next.
    pub fn apply_style(&mut self, ctx: &egui::Context, edit: impl Fn(&mut Style)) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        edit(&mut self.typing);
        let (a, b) = self.selection();
        if a == b {
            return;
        }
        let old = self.doc.flow.styles[a..b].to_vec();
        let mut new = old.clone();
        for st in &mut new {
            let para = st.para;
            edit(st);
            st.para = para; // character edits never touch paragraph formatting
        }
        if new == old {
            return;
        }
        let now = ctx.input(|i| i.time);
        self.doc.apply(Edit::Restyle { at: a, old, new }, now);
        self.doc.paginate_after(ctx, &self.typing, a, b, 0, 0);
        ctx.request_repaint();
    }

    /// Change the format of every paragraph the selection touches.
    pub fn set_para(&mut self, ctx: &egui::Context, edit: impl Fn(&mut ParaAttrs)) {
        self.set_para_with_size(ctx, |p, _| edit(p));
    }

    pub fn set_para_with_size(&mut self, ctx: &egui::Context, edit: impl Fn(&mut ParaAttrs, f32)) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let (a, b) = self.selection();
        let (ps, _) = self.doc.para_start(a);
        let last_char = b.min(self.max_caret());
        let (end, _) = self.doc.term_from(last_char, self.doc.char_to_byte(last_char));
        let range = ps..end + 1;
        let old = self.doc.flow.styles[range.clone()].to_vec();
        let mut new = old.clone();
        for (k, st) in new.iter_mut().enumerate() {
            if self.doc.char_at(ps + k).is_some_and(is_terminator) {
                let size = st.size;
                edit(&mut st.para, size);
            }
        }
        if new == old {
            return;
        }
        let now = ctx.input(|i| i.time);
        let len = range.len();
        self.doc.apply(Edit::Restyle { at: ps, old, new }, now);
        self.doc.paginate_after(ctx, &self.typing, ps, ps + len, 0, 0);
        ctx.request_repaint();
    }

    /// Toggle list `kind` on every paragraph the selection touches. Clicking the active kind turns
    /// the list off (resetting indent); turning a list on turns headings back into body text.
    pub fn set_list(&mut self, ctx: &egui::Context, kind: ListKind) {
        let cur = self.doc.para_attrs_at(self.caret).list;
        let same = if kind.is_check() { cur.is_check() } else { cur == kind };
        let next = if same { ListKind::None } else { kind };
        self.set_para(ctx, |p| {
            if next == ListKind::None {
                p.list = ListKind::None;
                p.indent = 0;
            } else {
                if p.is_heading() {
                    p.set_kind(ParaKind::Body);
                }
                if !(next.is_check() && p.list.is_check()) {
                    p.list = next;
                }
            }
        });
    }

    /// Nest or un-nest every list item the selection touches by `delta` (+1 or -1).
    pub fn indent_list(&mut self, ctx: &egui::Context, delta: i8) {
        self.set_para(ctx, |p| {
            if p.list != ListKind::None {
                p.indent = (p.indent as i16 + i16::from(delta)).clamp(0, i16::from(MAX_LIST_INDENT)) as u8;
            }
        });
    }

    /// Toggle the checklist item containing char `pos` between unchecked and checked.
    pub fn toggle_checkbox(&mut self, ctx: &egui::Context, pos: usize) {
        if !self.can_edit() {
            return;
        }
        let pos = pos.min(self.max_caret());
        let (tc, _) = self.doc.term_from(pos, self.doc.char_to_byte(pos));
        let mark = self.doc.flow.styles[tc].clone();
        let next = match mark.para.list {
            ListKind::Check => ListKind::Checked,
            ListKind::Checked => ListKind::Check,
            _ => return,
        };
        let updated = mark.with_para(ParaAttrs { list: next, ..mark.para });
        let now = ctx.input(|i| i.time);
        self.doc.apply(Edit::Restyle { at: tc, old: vec![mark], new: vec![updated] }, now);
        self.doc.paginate_after(ctx, &self.typing, tc, tc + 1, 0, 0);
        ctx.request_repaint();
    }

    /// Take up the formatting to copy, or put it down again: the selected text box's, else the look
    /// of the letters at the start of the selection (at the caret, what would be typed) and the
    /// format of their paragraph.
    pub fn toggle_brush(&mut self) {
        if self.brush.take().is_some() {
            return;
        }
        let picked = match self.boxes.selected.and_then(|id| self.text_box(id)) {
            Some(b) => b.style.clone(),
            None => {
                let (a, b) = self.selection();
                let look = if a < b { &self.doc.flow.styles[a] } else { &self.typing };
                look.with_para(self.doc.para_attrs_at(a))
            }
        };
        self.brush = Some(picked);
    }

    /// Put the formatting taken up onto the selection, or onto the word at the caret, in one undo
    /// step: the letters take its look, and paragraphs selected whole its paragraph format too. A
    /// word painted reformats only its letters, since the brush is used once and a click is how it
    /// lands. Then the brush is put down.
    pub fn paint_format(&mut self, ctx: &egui::Context) {
        let Some(brush) = self.brush.take() else { return };
        let (a, b) = if self.has_selection() { self.selection() } else { self.word_range_at(self.caret) };
        if a == b {
            return;
        }
        let (ps, _) = self.doc.para_start(a);
        let last_char = b.min(self.max_caret());
        let (end, _) = self.doc.term_from(last_char, self.doc.char_to_byte(last_char));
        let range = ps..end + 1;
        let old = self.doc.flow.styles[range.clone()].to_vec();
        let mut new = old.clone();
        let mut para = ps;
        for (k, st) in new.iter_mut().enumerate() {
            let c = ps + k;
            if (a..b).contains(&c) {
                st.take_look(&brush);
            }
            if self.doc.char_at(c).is_some_and(is_terminator) {
                // Whole: from its first char to its end, an empty one by its mark.
                if a <= para && b >= c && b > para {
                    st.para = brush.para;
                }
                para = c + 1;
            }
        }
        self.typing.take_look(&brush);
        if new == old {
            return;
        }
        let now = ctx.input(|i| i.time);
        let len = range.len();
        self.doc.apply(Edit::Restyle { at: ps, old, new }, now);
        self.doc.paginate_after(ctx, &self.typing, ps, ps + len, 0, 0);
        ctx.request_repaint();
    }

    // ------------------------------------------------------------------ history, setup

    /// Undo or redo one step and put the caret where the change happened.
    pub fn step_history(&mut self, ctx: &egui::Context, redo: bool) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        let caret = if redo { self.doc.redo() } else { self.doc.undo() };
        let Some(caret) = caret else { return };
        self.doc.full_paginate(ctx, &self.typing);
        self.set_caret(ctx, caret.min(self.max_caret()), false);
    }

    /// Swap in new page settings and reflow the whole document.
    pub fn set_setup(&mut self, ctx: &egui::Context, mut setup: PageSetup) {
        // Another device holds the pen (R34).
        if !self.can_edit() {
            return;
        }
        setup.clamp_margins();
        let contents_added = setup.contents && !self.doc.setup.contents;
        // The page being read stays in view: the one its first char goes to, not the caret's (R5).
        let shown = self.target.min(self.last());
        let story = self.doc.spans[shown].contents.is_none();
        let first = self.doc.spans[shown].start;
        self.doc.setup = setup;
        self.doc.version += 1;
        self.doc.full_paginate(ctx, &self.typing);
        let (c, a) = (self.caret.min(self.max_caret()), self.anchor.min(self.max_caret()));
        (self.caret, self.anchor) = (c, a);
        if contents_added {
            self.turn_to(ctx, 0, false);
            return;
        }
        // The same text, so no page turns: it is there at once.
        let to = if story { self.doc.page_of(first) } else { shown.min(self.last()) };
        self.target = to;
        self.pos = to as f32;
        ctx.request_repaint();
    }

    // ------------------------------------------------------------------ the page surface

    /// Draw the page that is being edited, and handle clicking and dragging on it.
    pub fn editor_surface(&mut self, ui: &mut egui::Ui, page_rect: Rect, i: usize, interactive: bool) {
        let ctx = ui.ctx().clone();
        let sc = self.scale_of(page_rect);
        let setup = &self.doc.setup;
        let content = Rect::from_min_size(page_rect.min + setup.margin_origin() * sc, setup.content_size() * sc);
        let mut layout = self.page_layout(&ctx, i, sc);
        let start = self.doc.spans[i].start;
        let page_len = self.doc.spans[i].chars() + usize::from(self.doc.hard_end(i));

        // Selection, then text, then caret.
        let (a, b) = self.selection();
        let story = self.doc.spans[i].contents.is_none();
        if story && a != b && b > start && a < start + page_len + 1 {
            let (la, lb) = (a.saturating_sub(start), (b - start).min(page_len + 1));
            for r in layout.selection_rects(la, lb) {
                let color = crate::theme::pal().accent.gamma_multiply(0.45);
                ui.painter().rect_filled(r.translate(content.min.to_vec2()), 1.0, color);
            }
        }
        // A chapter title in the dragon's feet, or below the balloon, is drawn where it hangs; it lies in its place all the
        // while, for the caret and the page breaks (`eggs.rs`).
        // The galley's own rect, not its size from `x`: a centered title is placed by its middle.
        let mut lifted = None;
        if let Some((by, pose, range)) = self.lifting(&ctx, i) {
            let title = |p: &crate::layout::ParaLayout| p.start >= range.start && p.end <= range.end;
            let place = layout.paras.iter().filter(|p| title(p)).map(|p| p.galley.rect.translate(content.min.to_vec2() + vec2(p.x, p.y)));
            self.eggs.place = place.reduce(|a, b| a.union(b));
            if let Some(place) = self.eggs.place {
                let by = self.title_offset(by, pose, place, page_rect);
                layout.paras.iter_mut().filter(|p| title(p)).for_each(|p| (p.x, p.y) = (p.x + by.x, p.y + by.y));
                lifted = Some((range, by));
            }
        }
        self.paint_layout(ui.painter(), &layout, content.min);
        if let Some((range, by)) = lifted {
            let title = |p: &crate::layout::ParaLayout| p.start >= range.start && p.end <= range.end;
            layout.paras.iter_mut().filter(|p| title(p)).for_each(|p| (p.x, p.y) = (p.x - by.x, p.y - by.y));
        }

        if a != b {
            // Pictures are drawn over the highlight, so tint them afterwards.
            let (la, lb) = (a.saturating_sub(start), (b.saturating_sub(start)).min(page_len + 1));
            for p in layout.paras.iter().filter(|p| p.image.is_some() && la < p.end && lb > p.start) {
                if let Some(img) = p.image {
                    let r = img.rect.translate(vec2(0.0, p.y) + content.min.to_vec2());
                    ui.painter().rect_filled(r, 1.0, crate::theme::pal().accent.gamma_multiply(0.35));
                }
            }
        }

        let caret_here = self.doc.page_of(self.caret) == i;
        if caret_here {
            let local = self.caret - start;
            let r = layout.caret_rect(local, self.prefer_next).translate(content.min.to_vec2());
            if interactive {
                let on_page = Rect::from_min_size(((r.min - page_rect.min) / sc).to_pos2(), r.size() / sc);
                self.caret_seen = Some((self.caret, self.doc.version, on_page));
            }
            let now = ctx.input(|inp| inp.time);
            let phase = (now - self.blink_epoch) % 1.06;
            if phase < 0.53 && !ctx.egui_wants_keyboard_input() {
                let x = r.left();
                ui.painter().line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new((1.4 * sc).max(1.0), INK));
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(if phase < 0.53 { (530.0 - phase * 1000.0) as u64 } else { (1060.0 - phase * 1000.0) as u64 } + 20));
            if !ctx.egui_wants_keyboard_input() {
                ui.output_mut(|o| {
                    o.ime = Some(IMEOutput {
                        purpose: egui::IMEPurpose::Normal,
                        rect: content,
                        cursor_rect: r,
                        should_interrupt_composition: false,
                    })
                });
            }
        }

        // Where a dragged picture would land.
        if let Some((_, y)) = self.pic_drag.as_ref().and_then(|d| d.drop) {
            let y = content.min.y + y;
            ui.painter().line_segment([pos2(content.left(), y), pos2(content.right(), y)], Stroke::new(2.5, crate::theme::pal().accent));
        }

        // Resize handles around a selected picture.
        let picture = self.selected_picture_box(&layout, content, start);
        if let Some((_, rect)) = picture {
            for h in Handle::ALL {
                let c = h.pos(rect);
                let sq = Rect::from_center_size(c, vec2(9.0, 9.0));
                ui.painter().rect_filled(sq, 2.0, egui::Color32::WHITE);
                ui.painter().rect_stroke(sq, 2.0, Stroke::new(1.5, crate::theme::pal().accent), egui::StrokeKind::Outside);
            }
        }

        if !interactive {
            return;
        }
        let boxes = self.box_hits(&ctx, page_rect, i);
        self.mouse(ui, &layout, content, i, picture, &boxes);
    }

    /// The selected picture (if the selection is exactly one, on this page) and where it is on screen.
    fn selected_picture_box(&self, layout: &PageLayout, content: Rect, page_start: usize) -> Option<(u32, Rect)> {
        let (from, _) = self.picture_paragraph()?;
        let p = layout.paras.iter().find(|p| p.image.is_some() && page_start + p.start == from)?;
        let img = p.image?;
        Some((img.id, img.rect.translate(content.min.to_vec2() + vec2(0.0, p.y))))
    }

    /// The pointer on the page: `boxes` are where text boxes lie on it, which take it there.
    fn mouse(&mut self, ui: &mut egui::Ui, layout: &PageLayout, content: Rect, i: usize, picture: Option<(u32, Rect)>, boxes: &[Rect]) {
        let ctx = ui.ctx().clone();
        let sc = layout.scale;
        let resp = ui.interact(content.expand(6.0), Id::new("editor"), Sense::click_and_drag());
        // A tap on the page is to write there: on a touch screen that brings the keyboard (`hold_keyboard`).
        if resp.clicked() && self.writing.is_none() {
            self.writing = Some(ctx.content_rect().height());
        }
        // Drawn later on the same layer, the boxes do not hide the page from `contains_pointer` (R16).
        let over_box = ctx.input(|inp| inp.pointer.latest_pos()).is_some_and(|p| boxes.iter().any(|r| r.contains(p)));

        // Resize handles sit on top of the editor.
        let mut over_handle = false;
        if let Some((id, rect)) = picture {
            for h in Handle::ALL {
                let hr = Rect::from_center_size(h.pos(rect), vec2(13.0, 13.0));
                let r = ui.interact(hr, Id::new(("pic_handle", h.kx, h.ky)), Sense::drag());
                if r.hovered() || r.dragged() {
                    over_handle = true;
                    ui.output_mut(|o| o.cursor_icon = h.cursor());
                }
                if r.drag_started() {
                    let start_width = self.doc.image(id).map_or(0.0, |im| im.width_pt);
                    self.resize = Some(ResizeDrag { id, handle: h, start_width, dragged: Vec2::ZERO });
                }
                if r.dragged() {
                    if let Some(rs) = &mut self.resize {
                        rs.dragged += r.drag_delta() / sc;
                        let aspect = self.doc.image(rs.id).map_or(1.0, |im| im.aspect());
                        let width = rs.handle.new_width(rs.start_width, aspect, rs.dragged);
                        let id = rs.id;
                        self.set_image_width(&ctx, id, width);
                    }
                }
                if r.drag_stopped() {
                    self.resize = None;
                }
            }
        }
        if resp.hovered() && !self.ctrl_down && !over_handle && !over_box {
            let pointer = ctx.input(|inp| inp.pointer.latest_pos());
            let on_picture = pointer.is_some_and(|p| layout.image_at(p - content.min).is_some());
            let on_link = pointer.is_some_and(|p| layout.link_at(p - content.min).is_some());
            let on_check = pointer.is_some_and(|p| layout.checkbox_at(p - content.min).is_some());
            ui.output_mut(|o| {
                o.cursor_icon = match (on_picture, on_link || on_check) {
                    (true, _) => egui::CursorIcon::Grab,
                    (_, true) => egui::CursorIcon::PointingHand,
                    _ if self.brush.is_some() => egui::CursorIcon::Copy,
                    _ => egui::CursorIcon::Text,
                }
            });
        }
        if self.ctrl_down || over_handle || self.resize.is_some() {
            return; // Ctrl+drag moves the page; handles do their own thing
        }

        let start = self.doc.spans[i].start;
        // Where a point puts the caret, if on this page: the contents' later pages have no text
        // of their own, and their spots before and after the contents are on other pages.
        let at = |doc: &crate::model::Doc, p: egui::Pos2| Some(start + layout.hit(p - content.min)).filter(|&c| doc.page_of(c) == i);
        // A drag past the last line ends the selection at the page's end, not at the next page's start.
        let within = |doc: &crate::model::Doc, p: egui::Pos2| {
            let c = start + layout.hit(p - content.min);
            let c = if c > start && doc.page_of(c) != i { c - 1 } else { c };
            Some(c).filter(|&c| doc.page_of(c) == i)
        };
        let (pressed, secondary, released, down, shift, pos) = ctx.input(|inp| {
            (
                inp.pointer.primary_pressed(),
                inp.pointer.secondary_pressed(),
                inp.pointer.primary_released(),
                inp.pointer.primary_down(),
                inp.modifiers.shift,
                inp.pointer.latest_pos(),
            )
        });

        // Right click on a picture opens its menu.
        if secondary && resp.contains_pointer() && !over_box {
            self.pic_menu = None;
            if let Some(p) = pos {
                if let Some(pic) = layout.image_at(p - content.min) {
                    self.anchor = start + pic.start;
                    self.set_caret(&ctx, start + pic.end, true);
                    self.pic_menu = Some(p);
                    self.pic_menu_fresh = true;
                }
            }
        }

        // A press by a finger, though its touch may not have come yet (`platform::pressed_by_finger`).
        let by_finger = pressed && (crate::platform::pressed_by_finger() || ctx.input(|inp| inp.any_touches()));
        let two = ctx.input(|inp| inp.multi_touch().is_some());
        if by_finger && (self.finger.is_some() || two) {
            // eframe presses again as the finger's touch comes, where it is, and for every other
            // finger: only another finger counts, and then this one is a pinch, not a tap or a swipe.
            let here = pos.zip(self.finger.as_ref()).is_some_and(|(p, f)| (p - f.last).length() <= FINGER_STILL);
            if two || !here {
                self.finger = None;
            }
        } else if pressed && resp.contains_pointer() && !over_box {
            if let Some(p) = resp.interact_pointer_pos().or(pos) {
                self.pic_drag = None;
                self.sel_drag = None;
                // Back to the story: a text box selected is let go.
                self.boxes = Default::default();
                if let Some(page) = layout.link_at(p - content.min).filter(|_| !shift) {
                    // A line of the contents leads to its chapter, the caret too, like a link.
                    self.set_caret(&ctx, self.doc.spans[page].start, false);
                } else if let Some(pic) = layout.image_at(p - content.min) {
                    // Clicking a picture selects it; dragging it moves it.
                    let (s, e) = (start + pic.start, start + pic.end);
                    self.anchor = s;
                    self.set_caret(&ctx, e, true);
                    self.pic_drag = Some(PicDrag { from: s, press: p, drop: None });
                } else if by_finger {
                    // A finger shows what it is for before the caret moves (see `Finger`).
                    self.finger = Some(Finger { from: p, last: p, since: ctx.input(|inp| inp.time), way: None });
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(FINGER_HOLD));
                } else if let Some(local) = layout.checkbox_at(p - content.min).filter(|_| !shift) {
                    self.toggle_checkbox(&ctx, start + local);
                } else {
                    if let Some(c) = at(&self.doc, p) {
                        self.set_caret(&ctx, c, shift);
                    }
                    self.sel_drag = Some(SelDrag::default());
                }
                self.want_x = None;
            }
        } else if resp.dragged() || (down && self.sel_drag.is_some()) {
            // The drag goes on after a page turned under it, where egui may have lost it.
            if let Some(p) = resp.interact_pointer_pos().or(pos) {
                if let Some(d) = &mut self.pic_drag {
                    if (p - d.press).length() > 5.0 {
                        d.drop = layout.drop_boundary(p.y - content.min.y).map(|(local, y)| (start + local, y));
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grabbing);
                    }
                } else if self.sel_drag.is_some() && !self.drag_past_edge(&ctx, i, content, sc, p) {
                    if let Some(c) = within(&self.doc, p) {
                        self.set_caret(&ctx, c, true);
                    }
                }
            }
        }
        if let Some(mut f) = self.finger.take() {
            let p = pos.unwrap_or(f.last);
            let moved = p - f.from;
            let since = ctx.input(|inp| inp.time) - f.since;
            let mut keep = down;
            if ctx.input(|inp| inp.multi_touch().is_some()) {
                keep = false; // a second finger: a pinch, or two fingers moving the page
            } else if !down {
                // Lifted without moving: a tap.
                if f.way.is_none() {
                    if let Some(local) = layout.checkbox_at(f.from - content.min) {
                        self.toggle_checkbox(&ctx, start + local);
                    } else if let Some(c) = at(&self.doc, f.from) {
                        self.set_caret(&ctx, c, shift);
                        self.want_x = None;
                    }
                }
            } else {
                match f.way {
                    None if moved.length() > FINGER_STILL => {
                        f.way = Some(if moved.x.abs() > moved.y.abs() { FingerWay::Turn(false) } else { FingerWay::Scroll });
                    }
                    None if since >= FINGER_HOLD => {
                        // From here on it is a mouse dragging out a selection.
                        keep = false;
                        if let Some(c) = at(&self.doc, f.from) {
                            self.set_caret(&ctx, c, false);
                        }
                        self.sel_drag = Some(SelDrag::default());
                    }
                    None => ctx.request_repaint_after(std::time::Duration::from_secs_f64(FINGER_HOLD - since)),
                    _ => {}
                }
                match f.way {
                    // Fingers moving left go forward, like turning a page; one page a swipe.
                    Some(FingerWay::Turn(false)) if moved.x.abs() >= FINGER_TURN => {
                        f.way = Some(FingerWay::Turn(true));
                        let to = if moved.x < 0.0 { (self.target + 1).min(self.last()) } else { self.target.saturating_sub(1) };
                        if to != self.target {
                            self.turn_to(&ctx, to, false);
                            self.swiped = true;
                        }
                    }
                    Some(FingerWay::Scroll) => self.finger_pan += p - f.last,
                    _ => {}
                }
            }
            f.last = p;
            if keep {
                self.finger = Some(f);
            }
        }
        // With formatting taken up, letting go of a selection (or a click) puts it down there.
        let paint = released && self.sel_drag.is_some() && self.brush.is_some();
        // Asking Claude by cursor, letting go of a selection offers the commands for it.
        let offer = released && self.sel_drag.is_some() && !paint && self.pen && self.picking == crate::claude::Picking::Cursor;
        if !down {
            self.sel_drag = None;
        }
        if released {
            if let Some(d) = self.pic_drag.take() {
                if let Some((boundary, _)) = d.drop {
                    self.move_picture(&ctx, d.from, boundary);
                }
            }
        }
        if resp.double_clicked() && self.pic_drag.is_none() && layout.image_at(pos.map_or(Vec2::ZERO.to_pos2(), |p| p) - content.min).is_none() {
            if let Some(c) = resp.interact_pointer_pos().and_then(|p| at(&self.doc, p)) {
                let (a, b) = self.word_range_at(c);
                self.anchor = a;
                self.set_caret(&ctx, b, true);
            }
        } else if resp.triple_clicked() && layout.image_at(pos.unwrap_or_default() - content.min).is_none() {
            if let Some(c) = resp.interact_pointer_pos().and_then(|p| at(&self.doc, p)) {
                let (ps, _) = self.doc.para_start(c);
                let (end, _) = self.doc.term_from(c, self.doc.char_to_byte(c));
                self.anchor = ps;
                self.set_caret(&ctx, (end + 1).min(self.max_caret()), true);
            }
        }
        if paint {
            self.paint_format(&ctx);
        }
        if let (true, true, Some(p)) = (offer, self.has_selection(), pos) {
            self.offer_commands(p);
        }
    }

    /// Turn to the page before or after `i` if a dragged selection is well past the top or bottom
    /// of the writing area, the selection reaching onto it. Not onto the contents: they hold no text.
    fn drag_past_edge(&mut self, ctx: &egui::Context, i: usize, content: Rect, sc: f32, p: egui::Pos2) -> bool {
        if content.y_range().contains(p.y) {
            if let Some(d) = &mut self.sel_drag {
                *d = SelDrag::default();
            }
            return false;
        }
        let to = if p.y > content.bottom() + EDGE_PAST * sc {
            Some(i + 1).filter(|&to| to <= self.last())
        } else if p.y < content.top() - EDGE_PAST * sc {
            i.checked_sub(1)
        } else {
            return false; // in the margin: the selection goes to the first or last line
        };
        let story = |j: usize| self.doc.spans[j].contents.is_none();
        let Some(to) = to.filter(|&to| story(i) && story(to)) else { return false };
        let Some(d) = &mut self.sel_drag else { return false };
        let now = ctx.input(|inp| inp.time);
        let since = *d.beyond_since.get_or_insert(now);
        if d.turned && now - since < EDGE_REPEAT {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(EDGE_REPEAT - (now - since)));
            return false;
        }
        *d = SelDrag { beyond_since: None, turned: true };
        // Forwards, the caret goes to the next page's start; backwards, to the last spot of the page before.
        let c = if to > i { self.doc.spans[to].start } else { self.doc.spans[i].start - 1 };
        self.set_caret(ctx, c, true);
        true
    }

    pub fn paint_layout(&self, painter: &egui::Painter, layout: &PageLayout, origin: egui::Pos2) {
        for ink in layout.ink(origin) {
            match ink {
                Ink::Picture(img) => {
                    if let Some(tex) = self.textures.get(&img.id) {
                        painter.add(egui::Shape::mesh(crate::images::picture_mesh(tex.id(), img.rect, img.rotation, egui::Color32::WHITE)));
                    }
                }
                other => painter.extend(other.shape()),
            }
        }
    }

    /// Layout of page `i` for drawing, with note and search highlights.
    pub fn page_layout(&self, ctx: &egui::Context, i: usize, scale: f32) -> PageLayout {
        self.doc.layout_page(ctx, i, scale, &self.page_marks(i))
    }
}

/// An event that only reads the story, as a device following another may do (R34): copying, and
/// keys that move, select, find or print, not ones that change it.
fn reads_only(e: &Event) -> bool {
    match e {
        Event::Copy => true,
        Event::Key { key, modifiers, .. } => {
            let moves = matches!(
                key,
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Escape
            );
            moves && !modifiers.alt || modifiers.command && matches!(key, Key::A | Key::C | Key::F | Key::P | Key::Plus | Key::Minus | Key::Equals | Key::Num0)
        }
        _ => !matches!(e, Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_)),
    }
}
