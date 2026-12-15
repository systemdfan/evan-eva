// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! One file, one record or one frame as JSON, for a host that is a program.
//!
//! There is no serde here: the crate has no dependencies, so the literals are built by
//! hand. That is not an accident. It keeps the shape of the output under the same review
//! as the claims inside it, and a golden file of a hand-built document tests the model
//! rather than a serialiser's defaults.
//!
//! # The one convention that matters
//!
//! **Text is bytes, escaped so that they survive.** A body in a file is Shift-JIS and no
//! cp932 table is compiled into this project, so [`bytes`] writes the file's own bytes as
//! a JSON string in which every byte that is not printable ASCII becomes `\u00xx`. That
//! is lossless: a decoder gets the exact bytes back and can run its own cp932 table over
//! them, which is what a viewer needs and a guess would have destroyed. Every number is
//! an integer, because everything the core models is one.
//!
//! # The shape
//!
//! [`file()`] answers what a file is, [`record`] one record, [`plan`] one moment. Each puts
//! what this build cannot do where a program has to see it - a `needs` array of
//! `[object, name]` pairs - because a report that hides its gaps turns a reconstruction
//! into a legend.

use alloc::format;
use alloc::string::String;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write as _;

use evan_format::body::{Colour, Points, Rect};
use evan_format::plan::{FramePlan, Item, PairFlag, PlayerEvent, Timeline};
use evan_format::{Body, Level, Policy, Record, Scene, Stream};

use crate::text;
use crate::{hex, json_escape};

/// The words a report is written in, at the JSON end too.
///
/// A host parsing these values should get the same strings that appear in the text report and
/// in an SVG's `data-eva-*` attributes, so these are the text module's own functions re-exported
/// rather than a second spelling of them - and the reason they exist at all is that a script
/// switching on a role or a need has nothing to switch on otherwise.
pub use crate::text::{need_name, role_name};

/// A file, as a program reads it.
///
/// `data_size` is how many bytes the [`Stream`] was parsed from, which is the only way to know
/// how much of a file the framing did not reach. `read` is how the caller asked for it: the
/// driver mode and the container are the caller's rather than the file's, so a document without
/// them is a set of numbers with the unit taken off.
#[must_use]
pub fn file(stream: &Stream<'_>, scene: &Scene<'_>, data_size: usize, read: &Policy) -> String {
    let timeline = Timeline::new(scene);
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"eva\":1,\"read\":{},\"header\":{{\"name\":{},\"declaredSize\":{},\
         \"firstRecord\":{}}}",
        text::read_json(read),
        bytes(stream.header.name),
        stream.header.size,
        stream.header.first_record_offset(),
    );
    let _ = write!(
        out,
        ",\"framing\":{{\"status\":\"{}\",\"records\":{},\"consumed\":{},\"file\":{},\
         \"resyncs\":{}}}",
        stream.status().as_str(),
        stream.records().len(),
        stream.end(),
        data_size,
        numbers(stream.resyncs().iter().copied()),
    );
    let _ = write!(
        out,
        ",\"level\":{{\"value\":{},\"hex\":\"{:#06x}\"}}",
        scene.level.0, scene.level.0
    );
    let _ = write!(out, ",\"page\":{}", page(scene));
    let _ = write!(
        out,
        ",\"time\":{{\"pages\":{},\"frames\":{},\"totalCs\":{},\"gated\":{}}}",
        scene.pages.len(),
        timeline.frames.len(),
        timeline.total_cs,
        timeline
            .frames
            .iter()
            .filter(|frame| !frame.time_advances())
            .count(),
    );
    let _ = write!(
        out,
        ",\"show\":{{\"colour\":{},\"brush\":{},\"versionByte\":{}}}",
        scene
            .document
            .colour
            .map_or("null".to_string(), |paint| format!(
                "\"{:02x}{:02x}{:02x}\"",
                paint[0], paint[1], paint[2]
            )),
        scene
            .document
            .brush
            .map_or("null".to_string(), |brush| format!(
                "[{},{},\"unresolved meaning\"]",
                brush[0], brush[1]
            )),
        scene.document.version_byte,
    );
    let _ = write!(out, ",\"pages\":[");
    out.push_str(
        &scene
            .pages
            .iter()
            .map(|page| {
                let mut one = format!("{{\"number\":{}", page.number);
                let _ = write!(
                    one,
                    ",\"durationCs\":{},\"durationHigh\":{},\"closed\":{},\
                     \"objects\":{},\"containerMode\":{}",
                    page.duration_cs,
                    page.duration_high,
                    page.closed,
                    page.objects.end - page.objects.start,
                    page.container_mode,
                );
                if let Some(comment) = page.comment {
                    let _ = write!(one, ",\"label\":{}", bytes(comment));
                }
                one.push('}');
                one
            })
            .collect::<Vec<String>>()
            .join(","),
    );
    let _ = write!(out, "],\"objects\":[");
    out.push_str(
        &text::list_census(scene)
            .iter()
            .map(|(list, count)| format!("{{\"list\":\"{list}\",\"objects\":{count}}}"))
            .collect::<Vec<String>>()
            .join(","),
    );
    let _ = write!(
        out,
        "],\"dropped\":{{\"noTarget\":{},\"unresolvedSource\":{},\"rejected\":{},\
         \"unknownGroup\":{},\"shortFlagRuns\":{},\"shortContinuations\":{},\
         \"unmodelled\":{},\"total\":{}}}",
        scene.dropped.no_target,
        scene.dropped.unresolved_source,
        scene.dropped.rejected,
        scene.dropped.unknown_group,
        scene.dropped.short_flag_runs,
        scene.dropped.short_continuations,
        scene.dropped.unmodelled,
        scene.dropped.total(),
    );
    let _ = write!(
        out,
        ",\"resources\":{}",
        array(
            &scene
                .resources
                .iter()
                .map(|file| {
                    format!(
                        "{{\"kind\":{},\"name\":{},\"offset\":{},\"declaredSize\":{},\
                         \"inline\":{}}}",
                        file.kind,
                        bytes(file.name),
                        file.offset,
                        file.declared_size
                            .map_or("null".to_string(), |size| size.to_string()),
                        file.blob
                            .map_or("false".to_string(), |blob| blob.len().to_string()),
                    )
                })
                .collect::<Vec<String>>()
                .join(","),
        )
    );
    let _ = write!(out, ",\"needs\":{}", needs(scene));
    out.push('}');
    out
}

/// Every record in a file, as one document.
///
/// This is `evan dump --json` and it is the wasm module's `dump` verb, which is why it is here:
/// the two used to spell the same list differently, one carrying the level the file declared and
/// the other carrying the level it assumed, and a script reading either had to know which front
/// door it had asked. `level` is the level the records were read at, `levelDeclared` says whether
/// the file said so, and `bodyIncluded` is always true because [`record`] carries the decoder's
/// view of every payload - a host that reads it never has to ask twice.
#[must_use]
pub fn dump(stream: &Stream<'_>, level: Level, read: &Policy) -> String {
    let records: Vec<String> = stream
        .records()
        .iter()
        .map(|entry| record(entry, level))
        .collect();
    format!(
        "{{\"eva\":1,\"verb\":\"dump\",\"level\":{},\"levelDeclared\":{},\"read\":{},\
         \"bodyIncluded\":true,\"records\":[{}]}}",
        level.0,
        stream.level().is_some(),
        text::read_json(read),
        records.join(","),
    )
}

/// One record, as the line a script parses.
///
/// The `level` is the file's own: `'D`'s code and `'R`'s source index are read the other
/// way round below level 1 ([`Level::remaps_command_codes`],
/// [`Level::swaps_record_indices`]), and a record reported at the wrong level is a bug in
/// the caller rather than in this function.
#[must_use]
pub fn record(entry: &Record<'_>, level: Level) -> String {
    let mut out = format!(
        "{{\"offset\":{},\"tag\":{},\"tagShown\":\"{}\",\"attr\":{},\"length\":{}",
        entry.offset,
        entry.tag,
        text::display_tag(entry.tag),
        entry.attr,
        entry.body.len(),
    );
    let _ = write!(out, ",\"summary\":");
    json_escape(&mut out, &text::summary(entry, level));
    let _ = write!(out, ",\"body\":{}}}", body(entry, level));
    out
}

/// What the decoder read from one payload, as an object tagged by the variant's own name.
///
/// The names are [`Body`]'s variants, so a script's keys and the core's documentation use
/// the same words. The `Debug` text travels under `shown` as well: it is the one form that
/// cannot be missing a field, so a consumer that needs something this object has not grown
/// can read it instead of waiting for a release.
///
/// [`Body`]: evan_format::Body
#[must_use]
pub fn body(entry: &Record<'_>, level: Level) -> String {
    let decoded = Body::decode(entry);
    let (kind, mut fields): (&str, Vec<String>) = match &decoded {
        Body::Level { level, .. } => ("level", vec![format!("\"level\":{}", level.0)]),
        Body::PageSize {
            width_px,
            height_px,
            ..
        } => (
            "pageSize",
            vec![format!("\"widthPx\":{width_px},\"heightPx\":{height_px}")],
        ),
        Body::Brush { first, second, .. } => (
            "brush",
            vec![format!("\"first\":{first},\"second\":{second}")],
        ),
        Body::PageColour {
            selector, colour, ..
        } => (
            "pageColour",
            vec![format!(
                "\"selector\":{selector},\"colour\":\"{:02x}{:02x}{:02x}\"",
                colour[0], colour[1], colour[2]
            )],
        ),
        Body::EndPage { low, .. } => ("endPage", vec![format!("\"low\":{low}")]),
        Body::Label(label) => ("label", vec![format!("\"text\":{}", bytes(label))]),
        Body::File { kind, name, .. } => (
            "file",
            vec![format!("\"fileKind\":{kind},\"name\":{}", bytes(name))],
        ),
        Body::FilePlaceholder => ("filePlaceholder", Vec::new()),
        Body::Colours { fill0, fill1, pen } => (
            "colours",
            vec![
                format!("\"fill0\":\"{}\"", colour_hex(*fill0)),
                format!("\"fill1\":\"{}\"", colour_hex(*fill1)),
                format!("\"pen\":\"{}\"", colour_hex(*pen)),
            ],
        ),
        Body::Colour2 {
            selector,
            colour: paint,
            ..
        } => (
            "colour2",
            vec![
                format!("\"selector\":{selector}"),
                format!(
                    "\"colour\":{}",
                    paint.map_or_else(
                        || "null".to_string(),
                        |paint| format!("\"{}\"", colour_hex(paint))
                    )
                ),
            ],
        ),
        Body::GradientPoints { points, .. } => (
            "gradientPoints",
            vec![format!("\"points\":{}", points_json(points))],
        ),
        Body::String { index, text, .. } => (
            "string",
            vec![
                format!("\"index\":{index}"),
                format!("\"text\":{}", bytes(text)),
            ],
        ),
        Body::Hinting(hinting) => {
            let mut fields = vec![
                format!("\"abiu\":{}", hinting.abiu),
                format!("\"boxFlags\":{}", hinting.box_flags),
            ];
            if let Some(metrics) = hinting.metrics() {
                fields.push(format!(
                    "\"height\":{},\"width\":{},\"leading\":{},\"kern\":{}",
                    metrics.height, metrics.width, metrics.external_leading, metrics.kern
                ));
            }
            ("hinting", fields)
        }
        Body::PointFlags(flags) => ("pointFlags", vec![format!("\"bits\":\"{}\"", hex(flags))]),
        Body::Link { count, .. } => ("link", vec![format!("\"count\":{count}")]),
        Body::Vector { link, points, .. } => (
            "vector",
            vec![
                format!("\"link\":{link}"),
                format!("\"points\":{}", points_json(points)),
            ],
        ),
        Body::Translated(moved) => (
            "translated",
            vec![
                format!("\"x\":{}", moved.x),
                format!("\"y\":{}", moved.y),
                format!("\"source\":{}", moved.source(level)),
            ],
        ),
        Body::CopyFromPayload { source, .. } => {
            ("copyFromPayload", vec![format!("\"source\":{source}")])
        }
        Body::CopyFromAttribute(rest) => (
            "copyFromAttribute",
            vec![
                format!("\"source\":{}", entry.attr),
                format!("\"rest\":\"{}\"", hex(rest)),
            ],
        ),
        Body::Text { link, rect, text } => (
            "text",
            vec![
                format!("\"link\":{link}"),
                format!("\"rect\":{}", rectangle(*rect)),
                format!("\"text\":{}", bytes(text)),
            ],
        ),
        Body::Graph { link, points, .. } => (
            "graph",
            vec![
                format!("\"link\":{link}"),
                format!("\"points\":{}", points_json(points)),
            ],
        ),
        Body::Cast(cast) => (
            "cast",
            vec![
                format!("\"link\":{}", cast.link),
                format!("\"count\":{}", cast.count),
                format!("\"base\":{}", cast.base),
                format!("\"maxLayer\":{}", cast.max_layer),
                format!("\"phi\":{}", cast.phi),
                format!("\"theta\":{}", cast.theta),
                format!("\"psi\":{}", cast.psi),
            ],
        ),
        Body::Command(command) => {
            let mut fields = vec![
                format!("\"code\":{}", command.code),
                format!("\"codeForLevel\":{}", command.code_for(level)),
                format!("\"rect\":{}", rectangle(command.rect)),
                format!("\"args\":\"{}\"", hex(command.args)),
            ];
            if let Some(para) = command.para() {
                fields.push(format!("\"para\":{para}"));
            }
            ("command", fields)
        }
        Body::Ghost { link, .. } => ("ghost", vec![format!("\"link\":{link}")]),
        Body::Member { link, value, .. } => (
            "member",
            vec![format!("\"link\":{link}"), format!("\"value\":{value}")],
        ),
        Body::NoFields(rest) => (
            "noFields",
            vec![
                format!("\"attribute\":{}", entry.attr),
                format!("\"rest\":\"{}\"", hex(rest)),
            ],
        ),
        Body::Ignored(rest) => ("ignored", vec![format!("\"rest\":\"{}\"", hex(rest))]),
        Body::Resource { size, blob } => (
            "resource",
            vec![
                format!("\"size\":{size}"),
                format!("\"carried\":{}", blob.len()),
                format!("\"magic\":\"{}\"", hex(blob.get(0..4).unwrap_or_default())),
            ],
        ),
        Body::Raw(rest) => (
            "raw",
            vec![
                format!("\"length\":{}", rest.len()),
                format!("\"bytes\":\"{}\"", hex(rest)),
            ],
        ),
    };
    fields.retain(|field| !field.is_empty());
    let mut out = format!("{{\"kind\":\"{kind}\"");
    for field in fields {
        let _ = write!(out, ",{field}");
    }
    let _ = write!(out, ",\"shown\":");
    json_escape(&mut out, &format!("{decoded:?}"));
    out.push('}');
    out
}

/// One frame's plan, as the object a player would be handed.
#[must_use]
pub fn plan(plan: &FramePlan<'_>) -> String {
    let mut out = format!("{{\"eva\":1,\"frame\":{}", plan.frame);
    let _ = write!(
        out,
        ",\"startCs\":{},\"holdCs\":{},\"offsetCs\":{},\"hidden\":{},\"cutLinks\":{}",
        plan.start_cs, plan.hold_cs, plan.elapsed_cs, plan.hidden, plan.cut_links
    );
    let _ = write!(
        out,
        ",\"items\":[{}],\"side\":[{}],\"events\":[{}]",
        plan.items
            .iter()
            .map(item)
            .collect::<Vec<String>>()
            .join(","),
        plan.side
            .iter()
            .map(item)
            .collect::<Vec<String>>()
            .join(","),
        plan.events
            .iter()
            .map(event)
            .collect::<Vec<String>>()
            .join(","),
    );
    let _ = write!(
        out,
        ",\"needs\":[{}],\"graphs\":[{}],\"walked\":[{}]}}",
        plan.walked()
            .filter_map(|entry| entry.needs().map(|need| (entry.drawn.index, need)))
            .map(|(index, need)| format!("[{index},\"{}\"]", text::need_name(need)))
            .collect::<Vec<String>>()
            .join(","),
        plan.graphs()
            .map(|graph| graph.index.to_string())
            .collect::<Vec<String>>()
            .join(","),
        plan.walked()
            .map(|entry| format!(
                "[{},\"{}\",{}]",
                entry.named.index,
                text::role_name(entry.role),
                entry.drawn.index
            ))
            .collect::<Vec<String>>()
            .join(","),
    );
    out
}

/// One item: the pair block's three objects, its weight, and what the blend came to.
#[must_use]
pub fn item(entry: &Item<'_>) -> String {
    let mut out = format!("{{\"role\":\"{}\"", text::role_name(entry.role));
    let _ = write!(
        out,
        ",\"named\":{},\"drawn\":{},\"toward\":{},\"pair\":\"{}\",\"weight\":{},\
         \"weightDrawn\":{}",
        entry.named.index,
        entry.drawn.index,
        entry.toward.index,
        text::pair_name(entry.pair),
        entry.weights.toward(),
        entry.weights.drawn(),
    );
    let _ = write!(
        out,
        ",\"interpolated\":{}",
        if entry.pair == PairFlag::Pair {
            "true"
        } else {
            "false"
        }
    );
    let _ = write!(
        out,
        ",\"points\":[{}]",
        entry
            .points()
            .iter()
            // The same `[[x,y],…]` form, and the same unit, as `points_json`: a reader
            // must not have to know which of the two produced a number.
            .map(|point| format!("[{},{}]", point.x, point.y))
            .collect::<Vec<String>>()
            .join(","),
    );
    if let Some((fill, second, pen)) = entry.colours() {
        let _ = write!(
            out,
            ",\"fill\":\"{}\",\"fill1\":\"{}\",\"pen\":\"{}\",\"penStyle\":{}",
            colour_hex(fill),
            colour_hex(second),
            colour_hex(pen),
            pen.a
        );
    }
    if let Some(word) = entry.drawn.style_word() {
        let _ = write!(out, ",\"penWidth\":{word}");
    }
    if let Some(bounds) = entry.bounds() {
        let _ = write!(out, ",\"bounds\":{}", rectangle(bounds));
    }
    if let Some(text) = entry.drawn.text() {
        let _ = write!(out, ",\"text\":{}", bytes(text));
    }
    if let Some(graph) = entry.graph {
        let _ = write!(out, ",\"graph\":{}", graph.index);
    }
    if let Some(need) = entry.needs() {
        let _ = write!(out, ",\"needs\":\"{}\"", text::need_name(need));
    }
    out.push('}');
    out
}

/// One event, with its kind as a word and everything else as integers and bytes.
#[must_use]
pub fn event(entry: &PlayerEvent<'_>) -> String {
    match entry {
        PlayerEvent::FrameShown { frame, hold_cs } => {
            format!("{{\"kind\":\"frameShown\",\"frame\":{frame},\"holdCs\":{hold_cs}}}")
        }
        PlayerEvent::Labelled { text } => {
            format!("{{\"kind\":\"labelled\",\"text\":{}}}", bytes(text))
        }
        PlayerEvent::Command {
            object,
            code,
            argument,
        } => format!(
            "{{\"kind\":\"command\",\"object\":{object},\"code\":{code},\"para\":{},\
             \"needs\":\"command-meaning\"}}",
            argument.map_or_else(|| "null".to_string(), |para| para.to_string())
        ),
        PlayerEvent::Resource { kind, name, .. } => format!(
            "{{\"kind\":\"resource\",\"fileKind\":{kind},\"name\":{}}}",
            bytes(name)
        ),
    }
}

/// A run of bytes as a JSON string, losslessly.
///
/// Printable ASCII passes through; every other byte becomes `\\u00xx`. A decoder takes
/// each code point below `0x100` back to a byte and gets the file's own bytes, which is
/// how a Shift-JIS body survives a JSON round trip without this project pretending to read
/// it.
#[must_use]
pub fn bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    out.push('"');
    for byte in bytes {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7e => out.push(*byte as char),
            other => {
                let _ = write!(out, "\\u{other:04x}");
            }
        }
    }
    out.push('"');
    out
}

/// The page the file declared, or the fact that it never declared one.
fn page(scene: &Scene<'_>) -> String {
    match scene.document.size {
        Some(size) => format!(
            "{{\"declared\":true,\"width\":{},\"height\":{},\"widthPx\":{},\"heightPx\":{}}}",
            size.width,
            size.height,
            size.width_px(),
            size.height_px()
        ),
        None => "{\"declared\":false}".to_string(),
    }
}

fn needs(scene: &Scene<'_>) -> String {
    array(
        &scene
            .unresolved()
            .map(|(index, need)| format!("[{index},\"{}\"]", text::need_name(need)))
            .collect::<Vec<String>>()
            .join(","),
    )
}

/// Points as `[[x,y],…]`, in the unit the file stores them in.
fn points_json(points: &Points<'_>) -> String {
    array(
        &points
            .iter()
            .map(|point| format!("[{},{}]", point.x, point.y))
            .collect::<Vec<String>>()
            .join(","),
    )
}

fn rectangle(rect: Rect) -> String {
    format!(
        "{{\"left\":{},\"top\":{},\"right\":{},\"bottom\":{}}}",
        rect.left, rect.top, rect.right, rect.bottom
    )
}

/// A colour reference as eight hex digits, red first, the way the file orders them.
fn colour_hex(colour: Colour) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        colour.r, colour.g, colour.b, colour.a
    )
}

fn numbers(values: impl Iterator<Item = usize>) -> String {
    array(
        &values
            .map(|value| value.to_string())
            .collect::<Vec<String>>()
            .join(","),
    )
}

/// Wraps an already-joined list in brackets, because an empty one still has to be `[]`.
fn array(joined: &str) -> String {
    if joined.is_empty() {
        "[]".to_string()
    } else {
        format!("[{joined}]")
    }
}

#[cfg(test)]
mod tests {
    use super::{array, bytes, colour_hex};
    use evan_format::body::Colour;

    #[test]
    fn bytes_survive_the_round_trip_through_json() {
        assert_eq!(bytes(b"title 1"), "\"title 1\"");
        // The two escapes JSON needs for its own syntax, and nothing else.
        assert_eq!(bytes(b"a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(bytes(b""), "\"\"");
    }

    #[test]
    fn a_non_ascii_byte_becomes_a_code_point_a_decoder_can_read_back() {
        let text = bytes(&[0x82, 0xa0]);
        assert_eq!(text, "\"\\u0082\\u00a0\"");
    }

    #[test]
    fn a_colour_is_four_bytes_in_file_order() {
        assert_eq!(
            colour_hex(Colour {
                r: 0xff,
                g: 0x0a,
                b: 0x00,
                a: 0x80
            }),
            "ff0a0080"
        );
    }

    #[test]
    fn an_empty_list_is_still_an_array() {
        assert_eq!(array(""), "[]");
        assert_eq!(array("1,2"), "[1,2]");
    }
}
