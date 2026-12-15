// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The first render backend: one [`FramePlan`] as one SVG document.
//!
//! SVG is where a reconstruction of a draw path should land first, because it is
//! text: a drawing can be read without a device, diffed in a test, and opened in a
//! browser by anyone who wants to argue about it. It also matches the plug-in's own
//! model closely enough to be honest - a flat painter's-algorithm list of filled and
//! stroked polygons, no layering, no transform stack.
//!
//! # The geometry
//!
//! The user unit is the unit the format stores: 1/16 of a pixel. `'I`' declares the
//! page in pixels and the plug-in keeps it shifted left by four
//! ([`evan_format::PageSize`]), and every point travels in that unit until
//! a device divides it, so the root element declares `width`/`height` in pixels and a
//! `viewBox` in sixteenths. Nothing in a point is rounded, scaled or re-based on the
//! way, which is the property the golden files in this project depend on.
//!
//! # What it draws, and what it refuses
//!
//! It walks [`FramePlan::walked`] in order, which is the draw path's own order: the
//! draw list, then the side list the evaluator moved kinds 7, 9, `0x0c` and `0x0f` to
//! (`functions/0x100050a0.c:806-827`). Within it, it paints:
//!
//! * [`Role::Shape`]: the blended points as a polygon, filled with colourRef 0 and
//!   stroked with colourRef 2.
//! * [`Role::Rect`]: the same, as the box around the blended points.
//! * [`Role::Text`]: the string's bytes in a `data-eva-sjis` attribute, and no box and no
//!   glyph run. No cp932 table is compiled in here, and an undecoded byte pair is not a
//!   kana; the box is missing for a different reason, which is that no verified source for one
//!   has been found - `Item::bounds` walks points and a string has none, and the corners a `'T`'
//!   record carries are not yet settled to a field of the object this layer reads
//!   (`docs/STATUS.md` 11). A host that can read cp932 can still place the bytes itself.
//! * [`Role::Effect`], [`Role::Cast`], [`Role::Overlay`]: a box and a
//!   `data-eva-needs` attribute, because each one's device function is unresolved in a
//!   different way.
//!
//! It never paints a role [`Role::is_drawn`] excludes, and it never draws an object the
//! evaluator hid: the `param_2 == param_3` test returns before the pair walk, so the
//! object contributes nothing to the picture (`functions/0x100050a0.c:750-758`, and
//! [`FramePlan::hidden`] counts it).
//!
//! # Two things it deliberately does not do
//!
//! **It does not read the fourth colour byte as opacity.** The plug-in masks that byte
//! off before `CreateSolidBrush` and reads the alpha bytes separately
//! (`functions/0x1001a340.c:20`, `functions/0x100137d0.c:183`), and
//! [`docs/draw-path.md` §5.6](https://github.com/) is the recovery's evidence that
//! nothing on the solid path is translucent. Feeding byte 3 to `fill-opacity` would
//! draw a translucent version of a shape the original painted opaque. It travels as
//! `data-eva-*-alpha` instead, and [`Svg::use_alpha`] opts in for whoever wants it.
//!
//! **It does not guess at a curve.** A kind-2 object whose shape byte selects its four
//! control points is emitted as a straight polyline through the points it has, marked
//! `data-eva-approx="straight-polyline"`. Whether those points make a Bézier, and of
//! what degree, lives in the same unresolved sampler as the motion table
//! ([`FUN_10001c30`], whose output buffer Ghidra cannot square with the item at
//! `functions/0x1000d130.c:48-50`), and a plausible cubic that is wrong looks right.
//!
//! [`FUN_10001c30`]: https://github.com/

use alloc::format;
use alloc::string::String;
use alloc::string::ToString;
use alloc::vec::Vec;
use core::fmt::Write as _;

use evan_format::body::{Colour, Rect};
use evan_format::plan::{FramePlan, Item, Role};
use evan_format::scene::shape_selects_control_points;
use evan_format::{Object, PageSize, Scene};

use crate::text;
use crate::{colour, hex, point, sixteenths, xml_escape};

/// The switches a caller has to decide because the plug-in's answer is not recovered.
///
/// Every field is a switch precisely because the reconstruction cannot say which way it
/// should go; the settings pick *a* reading, and the element they affect says which one
/// in its own `data-eva-*` attributes.
// One bool per switch the command line has, so a caller writes
// `Svg { show_points: true, ..Default::default() }` and every document says with which
// readings it was made. Four switches that are each legal on their own do not want an enum
// with sixteen variants.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Svg {
    /// Paint the fourth colour byte as `fill-opacity` / `stroke-opacity`.
    ///
    /// Off by default, for the reason in the [module docs](self): the plug-in masks
    /// that byte away on the path that draws everything in the corpus.
    pub use_alpha: bool,
    /// Mark every blended vertex with a cross in the pen colour.
    ///
    /// This is how a reconstruction gets checked rather than admired: the vertices are
    /// the only thing in a frame the recovery is certain about, so a host that thinks a
    /// shape is wrong should look at its corners, not its silhouette.
    pub show_points: bool,
    /// Draw each item's [`Item::bounds`] as a box instead of its shape.
    ///
    /// The other way to see the parts a fill runs together, and the only one that stays
    /// honest about an item this backend cannot draw.
    pub show_bounds: bool,
    /// Paint only the objects the named frame listed, ignoring every object the pair
    /// walk pulled in from a neighbouring frame.
    ///
    /// A key-frame viewer: it answers "what does this page of the file hold", which is
    /// not the question "what is on screen at this centisecond", and the two answers
    /// differ by exactly the objects the chain walk reaches
    /// (`functions/0x100101c0.c:63-84`).
    pub named_only: bool,
}

impl Default for Svg {
    /// Every diagnostic off: the plainest reading of the frame.
    fn default() -> Self {
        Self {
            use_alpha: false,
            show_points: false,
            show_bounds: false,
            named_only: false,
        }
    }
}

impl Svg {
    /// The document for one frame's plan, on the page the file declared.
    ///
    /// A file with no `'I`' record gets a document sized to the drawing's own box and a
    /// comment saying so, rather than a made-up 320×240.
    #[must_use]
    pub fn render(
        &self,
        scene: &Scene<'_>,
        plan: &FramePlan<'_>,
        size: Option<PageSize>,
    ) -> String {
        let (width, height, declared) = match size {
            Some(size) => (i32::from(size.width), i32::from(size.height), true),
            None => match extent(plan) {
                Some(boxed) => (
                    i32::from(boxed.right).max(16),
                    i32::from(boxed.bottom).max(16),
                    false,
                ),
                None => (16, 16, false),
            },
        };
        let mut out = String::new();
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        let _ = writeln!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" \
             viewBox=\"0 0 {width} {height}\" data-eva-unit=\"1/16px\">",
            sixteenths(width),
            sixteenths(height),
        );
        out.push_str(&self.preamble(scene, plan, declared));

        if let Some(paint) = background(scene) {
            let _ = writeln!(
                out,
                "  <rect data-eva-role=\"background\" x=\"0\" y=\"0\" width=\"{width}\" \
                 height=\"{height}\" fill=\"{}\"/>",
                colour(paint)
            );
        }

        let mut painted = 0usize;
        let mut held_back = 0usize;
        for item in plan.walked() {
            if !item.role.is_drawn() {
                continue;
            }
            if self.named_only && item.drawn.index != item.named.index {
                held_back += 1;
                continue;
            }
            out.push_str(&self.element(item));
            painted += 1;
        }

        for event in &plan.events {
            let _ = writeln!(
                out,
                "  <!-- eva host event, not a drawing: {} -->",
                text::event(event)
            );
        }
        for (index, need) in scene.unresolved() {
            let _ = writeln!(
                out,
                "  <!-- eva object {index} needs {}, which no build of this project can do \
                 without its caller -->",
                text::need_name(need)
            );
        }
        let _ = writeln!(
            out,
            "  <!-- eva {painted} items painted, {held_back} held back by named-only, {} \
             hidden by the frame test, {} link cuts, {} of {} walked items were not drawable \
             kinds -->",
            plan.hidden,
            plan.cut_links,
            plan.walked().filter(|item| !item.role.is_drawn()).count(),
            plan.items.len() + plan.side.len(),
        );
        out.push_str("</svg>\n");
        out
    }

    /// The header comment: which frame this is, and the conventions a reader needs.
    fn preamble(self, scene: &Scene<'_>, plan: &FramePlan<'_>, declared: bool) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "  <!-- eva frame {}, {}cs into a {}cs hold, level {}, drawn by evan-view: an \
             independent implementation, not Sharp's renderer -->",
            plan.frame, plan.elapsed_cs, plan.hold_cs, scene.level,
        );
        if !declared {
            out.push_str("  <!-- eva no 'I' record: the page is the drawing's own box -->\n");
        }
        out.push_str(
            "  <!-- eva conventions: fill is colourRef 0, stroke is colourRef 2 and \
                      its width the style word at S+0x02, both in 1/16px; a colour's fourth \
                      byte is a style bucket or an alpha the solid path ignores, so it is \
                      carried as data and not applied. -->\n",
        );
        for note in self.notes() {
            let _ = writeln!(out, "  <!-- eva {note} -->");
        }
        out
    }

    /// One line per diagnostic that is on, so a file says what was done to make it.
    fn notes(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.show_bounds {
            out.push("show-bounds is on, so shapes are drawn as boxes rather than shapes");
        }
        if self.show_points {
            out.push("show-points is on, so every blended vertex carries a mark");
        }
        if self.named_only {
            out.push(
                "named-only is on, so a page's own objects are drawn rather than the ones \
                      is on screen",
            );
        }
        if self.use_alpha {
            out.push(
                "use-alpha is on, which the plug-in's solid path is not \
                      (docs/draw-path.md 5.6)",
            );
        }
        out
    }

    /// One item as one element: the shape it can draw, or a box that admits it cannot.
    fn element(self, item: &Item<'_>) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "  <{} data-eva-role=\"{}\" data-eva-obj=\"{}\"",
            self.tag(item),
            text::role_name(item.role),
            item.drawn.index
        );
        if item.drawn.index != item.named.index {
            let _ = write!(out, " data-eva-named=\"{}\"", item.named.index);
        }
        if let Some(graph) = item.graph {
            let _ = write!(out, " data-eva-graph=\"{}\"", graph.index);
        }
        if let Some(need) = item.needs() {
            let _ = write!(out, " data-eva-needs=\"{}\"", text::need_name(need));
        }
        if item.role == Role::Shape && shape_selects_control_points(item.drawn.shape_byte()) {
            // The four extra points exist (`functions/0x1000b840.c:24-46`) and this
            // backend does not know what to do with them. Its own attribute, so it can
            // never collide with the `data-eva-needs` above.
            let _ = write!(out, " data-eva-approx=\"straight-polyline\"");
        }
        let _ = write!(
            out,
            " data-eva-pair=\"{}\" data-eva-weight=\"{}\"",
            text::pair_name(item.pair),
            item.weights.toward()
        );
        // The bytes first, and before the geometry test below. An element with no shape still has a thing
        // to say, and this one is the whole reason the backend mentions text at all: `Role::Text` has no
        // points, so a string that waits behind the geometry arrives never. Its bytes go out as the file's
        // own bytes and nothing else - no decoded string, no guess at where the glyphs sit - because no
        // verified source for the box exists yet (`docs/STATUS.md` 11 says exactly what is unsettled).
        if let Some(string) = item.drawn.text().or_else(|| item.named.text()) {
            let _ = write!(out, " data-eva-sjis=\"{}\"", hex(string));
        }

        if let Some(shapes) = self.geometry(item) {
            out.push_str(&shapes);
        } else {
            out.push_str("/>\n");
            return out;
        }

        if let Some((fill, second, pen)) = item.colours() {
            let _ = write!(out, " fill=\"{}\"", colour(fill));
            let _ = write!(out, " data-eva-fill1=\"{}\"", colour(second));
            let _ = write!(out, " stroke=\"{}\"", colour(pen));
            let _ = write!(out, " data-eva-pen-style=\"{:#04x}\"", pen.a);
            if self.use_alpha {
                let _ = write!(out, " fill-opacity=\"{}\"", opacity(fill));
                let _ = write!(out, " stroke-opacity=\"{}\"", opacity(pen));
            } else {
                let _ = write!(out, " data-eva-fill-alpha=\"{:#04x}\"", fill.a);
                let _ = write!(out, " data-eva-pen-alpha=\"{:#04x}\"", pen.a);
            }
        }
        if let Some(width) = item.drawn.style_word() {
            // `*(ushort *)(S+0x02)` is the pen width (`functions/0x100137d0.c:126`) in the
            // same sixteenths as the points - and its low byte carries the shape flags the
            // line above reads, which is why the width is the whole word.
            let _ = write!(out, " stroke-width=\"{width}\"");
        }
        out.push_str("/>\n");

        if self.show_points {
            out.push_str(&marks(item));
        }
        out
    }

    /// The geometry attributes, or `None` when there is nothing of that shape to draw.
    fn geometry(self, item: &Item<'_>) -> Option<String> {
        if self.show_bounds {
            return Some(box_geometry(item.bounds()?));
        }
        match item.role {
            Role::Shape => {
                // Raw sixteenths, because the document's `viewBox` is in sixteenths: a
                // converted coordinate here would be drawn 16x too small.
                let points: Vec<String> = item.points().iter().map(point).collect();
                if points.len() < 2 {
                    return None;
                }
                Some(format!(" points=\"{}\"", points.join(" ")))
            }
            Role::Rect | Role::Text | Role::Effect | Role::Cast | Role::Overlay => {
                Some(box_geometry(item.bounds()?))
            }
            Role::Graph | Role::Points | Role::Member | Role::Placeholder | Role::Unmodelled => {
                None
            }
        }
    }

    fn tag(self, item: &Item<'_>) -> &'static str {
        if !self.show_bounds && item.role == Role::Shape {
            "polygon"
        } else {
            "rect"
        }
    }
}

/// The arm of a vertex mark, in the format's own unit: eight sixteenths, so half a pixel
/// across and visible at any page size.
const ARM: i32 = 8;

/// A small cross at each blended vertex, in the pen colour.
fn marks(item: &Item<'_>) -> String {
    let mut out = String::new();
    let stroke = item
        .colours()
        .map_or_else(|| "#000000".to_string(), |(_, _, pen)| colour(pen));
    for point in item.points() {
        let (x, y) = (i32::from(point.x), i32::from(point.y));
        let _ = writeln!(
            out,
            "  <path data-eva-mark=\"{}\" d=\"M{} {}h{}M{} {}v{}\" fill=\"none\" \
             stroke=\"{}\" stroke-width=\"2\"/>",
            item.drawn.index,
            x - ARM,
            y,
            ARM * 2,
            x,
            y - ARM,
            ARM * 2,
            stroke
        );
    }
    out
}

/// The box a `rect` needs, from the min and max of the blended points.
fn box_geometry(rect: Rect) -> String {
    format!(
        " x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
        rect.left,
        rect.top,
        i32::from(rect.right) - i32::from(rect.left),
        i32::from(rect.bottom) - i32::from(rect.top)
    )
}

/// The bottom-right corner of everything a plan draws, for a file that declared no page.
///
/// A frame that draws nothing has no extent, and `None` says so rather than inventing a
/// page for it.
fn extent(plan: &FramePlan<'_>) -> Option<Rect> {
    let mut out: Option<Rect> = None;
    for item in plan.walked() {
        if !item.role.is_drawn() {
            continue;
        }
        let Some(boxed) = item.bounds() else {
            continue;
        };
        match &mut out {
            Some(at) => {
                at.left = at.left.min(boxed.left);
                at.top = at.top.min(boxed.top);
                at.right = at.right.max(boxed.right);
                at.bottom = at.bottom.max(boxed.bottom);
            }
            None => out = Some(boxed),
        }
    }
    out
}

/// The page's own colour, which `'Z`' selector 1 writes to the show.
///
/// A file that never says one gets no background element at all, which is what a
/// transparent PNG wants and also the truth: this project has not recovered a default.
fn background(scene: &Scene<'_>) -> Option<Colour> {
    let [red, green, blue] = scene.document.colour?;
    Some(Colour {
        r: red,
        g: green,
        b: blue,
        a: 0xff,
    })
}

/// The fourth colour byte as an SVG opacity, on the request switch only.
///
/// 0 comes back as `0` and not as `1`: a caller that turned [`Svg::use_alpha`] on wants
/// what the byte says, and the byte says fully transparent.
fn opacity(colour: Colour) -> String {
    let hundredths = u32::from(colour.a) * 100 / 255;
    let whole = hundredths / 100;
    let rest = hundredths % 100;
    if rest == 0 {
        return format!("{whole}");
    }
    format!("{whole}.{rest:02}")
}

/// The page a document is drawn on: what `'I`' declared, when the file declared it.
#[must_use]
pub fn page_size(scene: &Scene<'_>) -> Option<PageSize> {
    scene.document.size
}

/// Escapes text for a `data-eva-*` attribute value.
///
/// Kept for a host that puts its own cp932-decoded text into the document; the bytes
/// this crate writes are hex, which needs no escaping.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::new();
    xml_escape(&mut out, text);
    out
}

/// One object as the reports name it, for a caller that wants to point at it.
#[must_use]
pub fn label(object: &Object<'_>) -> String {
    format!("obj#{}", object.index)
}

#[cfg(test)]
mod tests {
    use super::{extent, opacity, Svg};
    use alloc::vec::Vec;
    use evan_format::body::Colour;
    use evan_format::plan::FramePlan;

    /// A plan with nothing in it, which is what a frame whose every object was hidden
    /// comes down to.
    fn empty() -> FramePlan<'static> {
        FramePlan {
            frame: 0,
            elapsed_cs: 0,
            hold_cs: 0,
            start_cs: 0,
            items: Vec::new(),
            side: Vec::new(),
            events: Vec::new(),
            hidden: 0,
            cut_links: 0,
        }
    }

    #[test]
    fn an_opacity_is_the_byte_over_255_in_two_digits() {
        assert_eq!(
            opacity(Colour {
                r: 0,
                g: 0,
                b: 0,
                a: 0
            }),
            "0"
        );
        assert_eq!(
            opacity(Colour {
                r: 0,
                g: 0,
                b: 0,
                a: 255
            }),
            "1"
        );
        assert_eq!(
            opacity(Colour {
                r: 0,
                g: 0,
                b: 0,
                a: 128
            }),
            "0.50"
        );
        assert_eq!(
            opacity(Colour {
                r: 0,
                g: 0,
                b: 0,
                a: 204
            }),
            "0.80"
        );
    }

    #[test]
    fn a_frame_that_draws_nothing_has_no_extent_to_size_a_page_by() {
        assert!(extent(&empty()).is_none());
    }

    #[test]
    fn the_default_document_applies_no_alpha_and_says_nothing_extra() {
        let svg = Svg::default();
        assert!(!svg.use_alpha);
        assert!(svg.notes().is_empty());
    }

    #[test]
    fn every_switch_a_caller_turns_on_says_so_in_the_document() {
        let svg = Svg {
            use_alpha: true,
            show_points: true,
            show_bounds: true,
            named_only: true,
        };
        assert_eq!(svg.notes().len(), 4);
    }
}
