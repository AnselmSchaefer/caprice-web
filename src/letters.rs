//! The size letters are set at while the writer zooms.
//!
//! egui keeps a picture of every letter at every size it was ever set at, all in one texture, and
//! when that is full it is doubled and sent to the graphics card whole: a frame that hangs for 30
//! to 280 ms in the browser. A pinch has another zoom each frame, so setting the letters at each
//! filled it with pictures shown once. While the zoom is on the move they are set at the nearest of
//! a few sizes instead (`STEP` apart, the same ones each time) and drawn a little larger or smaller,
//! which nobody sees in letters that are moving; once it rests (`REST`) they are set at the zoom
//! itself, crisp. Only the letters: where everything lies and how large it is is the zoom's (R4).

use std::sync::Arc;

use eframe::egui::{self, Color32, Galley, Id, Pos2, emath::TSTransform, epaint::TextShape, text::LayoutJob};

/// How far apart the sizes letters are set at on the way are: no more than 7% from the zoom.
const STEP: f32 = 1.15;

/// How long the zoom has not changed when it rests, in seconds.
const REST: f64 = 0.15;

/// The zoom of the pages, and what their letters are set at.
#[derive(Clone, Copy)]
struct Zooming {
    zoom: f32,
    set: f32,
    /// When the zoom last changed.
    changed: f64,
}

fn id() -> Id {
    Id::new("letters-zooming")
}

/// The pages are drawn at `zoom` this frame. A single step (Ctrl+plus) is set at its zoom at once:
/// only a zoom that changed a moment ago too is on the move.
pub fn follow(ctx: &egui::Context, zoom: f32) {
    let now = ctx.input(|i| i.time);
    let was = ctx.data(|d| d.get_temp::<Zooming>(id()));
    let mut z = was.unwrap_or(Zooming { zoom, set: zoom, changed: f64::NEG_INFINITY });
    let moving = now - z.changed < REST;
    if zoom != z.zoom {
        z = Zooming { zoom, set: if moving { STEP.powf((zoom.ln() / STEP.ln()).round()) } else { zoom }, changed: now };
    } else if !moving {
        z.set = zoom;
    }
    if z.set != zoom {
        // Nothing else may ask for the frame that sets them crisp.
        ctx.request_repaint_after_secs((REST - (now - z.changed)).max(0.0) as f32 + 0.01);
    }
    ctx.data_mut(|d| d.insert_temp(id(), z));
}

/// The scale to set letters at that are drawn at scale `sc`: `sc` itself, unless the pages are
/// drawn at it and it is on the move. Never for page size, which pages are measured at.
pub fn set_at(ctx: &egui::Context, sc: f32) -> f32 {
    if (sc - 1.0).abs() < 1e-4 {
        return sc;
    }
    let z = ctx.data(|d| d.get_temp::<Zooming>(id()));
    z.filter(|z| (z.zoom - sc).abs() < 1e-4 * sc).map_or(sc, |z| if z.set == z.zoom { sc } else { z.set })
}

/// A job for scale `sc`, laid out: `job` makes it for the scale it is given.
pub fn lay(ctx: &egui::Context, sc: f32, job: impl FnOnce(f32) -> LayoutJob) -> Arc<Galley> {
    let set = set_at(ctx, sc);
    let job = job(set);
    scaled(ctx.fonts_mut(|f| f.layout_job(job)), sc / set)
}

/// `galley`, `k` times as large: its letters, and all that says where they are.
pub fn scaled(galley: Arc<Galley>, k: f32) -> Arc<Galley> {
    if k == 1.0 {
        return galley;
    }
    let mut text = TextShape::new(Pos2::ZERO, galley, Color32::BLACK);
    text.transform(TSTransform::from_scaling(k));
    // egui leaves the glyphs as they were, which the caret, clicks and selections go by.
    for placed in &mut Arc::make_mut(&mut text.galley).rows {
        for g in &mut Arc::make_mut(&mut placed.row).glyphs {
            g.pos = (g.pos.to_vec2() * k).to_pos2();
            for size in [&mut g.advance_width, &mut g.line_height, &mut g.font_ascent, &mut g.font_height, &mut g.font_face_ascent, &mut g.font_face_height] {
                *size *= k;
            }
            g.uv_rect.offset *= k;
            g.uv_rect.size *= k;
        }
    }
    text.galley
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::with_ctx;
    use crate::model::{Align, Doc, ListKind, ParaAttrs, Style};
    use eframe::egui::vec2;

    #[test]
    fn on_the_move_everything_on_a_page_is_where_it_is_at_rest_and_the_caret_with_it() {
        with_ctx(|ctx| {
            let mut d = Doc::new();
            let st = Style::new("x");
            let paras = [
                ("It was nearly midnight and the Prime Minister sat alone.", ParaAttrs::default()),
                ("one", ParaAttrs { list: ListKind::Numbered, ..ParaAttrs::default() }),
                ("done", ParaAttrs { list: ListKind::Checked, ..ParaAttrs::default() }),
                ("in the middle", ParaAttrs { align: Align::Center, ..ParaAttrs::default() }),
                ("right", ParaAttrs { align: Align::Right, spacing: 1.5, ..ParaAttrs::default() }),
            ];
            d.flow.text.clear();
            d.flow.styles.clear();
            for (text, attrs) in paras {
                d.flow.text.push_str(&format!("{text}\n"));
                d.flow.styles.extend(std::iter::repeat_n(st.clone(), text.chars().count()));
                d.flow.styles.push(st.with_para(attrs));
            }
            d.full_paginate(ctx, &st);
            let zoom = 1.72;
            let rest = d.layout_page(ctx, 0, zoom, &[]);
            follow(ctx, 1.7);
            follow(ctx, 1.71);
            follow(ctx, zoom);
            assert!((set_at(ctx, zoom) / zoom - 1.0).abs() > 0.01, "on the move");
            assert_eq!((set_at(ctx, 1.0), set_at(ctx, 0.5)), (1.0, 0.5), "only at the zoom of the pages");
            let moving = d.layout_page(ctx, 0, zoom, &[]);
            assert!((moving.height - rest.height).abs() < 0.05, "{} and {}", moving.height, rest.height);
            assert_eq!(moving.scale, zoom);
            for at in 0..d.flow.text.chars().count() {
                let (m, r) = (moving.caret_rect(at, true), rest.caret_rect(at, true));
                // Letters lie on whole pixels at the size they are set at, so a line is wider by a hair.
                assert!((m.left() - r.left()).abs() < 4.0 && (m.top() - r.top()).abs() < 1.6 && (m.height() - r.height()).abs() < 1.6, "at {at}: {m:?} and {r:?}");
                assert_eq!(moving.hit(m.center().to_vec2() + vec2(0.1, 0.0)), at, "a click there");
            }
        });
    }
}
