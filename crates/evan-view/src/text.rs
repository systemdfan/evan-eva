// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! One file, one record or one frame as a text report, for a person at a terminal.
//!
//! Everything here is one line per thing - a file, a record, an item, an event - because
//! that is what makes a report diffable, and a diffable report is how a change to the
//! reconstruction gets checked. The words are this project's own, chosen to say what the
//! plug-in does rather than repeat a name from the two external descriptions: `'G`' is a
//! *placeholder*, not a "ghost", because the pair walk steps through it
//! ([`Role::Placeholder`]).
//!
//! Three functions take a [`Level`] and use it in exactly two places, because that is
//! where the plug-in's own reading changes with it: a `'D`' command's code and an `'R`'
//! copy's source index ([`Level::remaps_command_codes`], [`Level::swaps_record_indices`]).
//!
//! [`Role::Placeholder`]: evan_format::plan::Role::Placeholder

use alloc::format;
use alloc::string::String;
use alloc::string::ToString;
use alloc::vec::Vec;
use core::fmt::Write as _;

use evan_format::body::{Points, Rect};
use evan_format::plan::{FramePlan, Item, PairFlag, PlayerEvent, Role, Timeline};
use evan_format::{Body, Level, List, Needs, Policy, Record, Scene, Stream, TAG_BINARY, TAG_END};

use crate::{colour, duration, hex, point, preview};

/// How the file was read, in the words that follow the word `read`.
///
/// One sentence in one place, because the CLI, the wasm host and every report either of them
/// prints have to agree about it: a reader comparing a drawing with a table has to know they came
/// from the same reading, and the two crates do not link each other. The driver mode and the
/// container are the caller's, not the file's, which is why no number in any report means
/// anything without this line next to it.
#[must_use]
pub fn reading(read: &Policy) -> String {
    format!(
        "as driver mode {}, {}",
        read.driver_mode,
        if read.has_container {
            "with a container to attach objects to"
        } else {
            "with nothing to attach objects to"
        }
    )
}

/// The first line of every report whose numbers depend on how the file was read.
#[must_use]
pub fn read_line(read: &Policy) -> String {
    format!("read     {}\n", reading(read))
}

/// The same fact for a script, in the two fields a script switches on.
#[must_use]
pub fn read_json(read: &Policy) -> String {
    format!(
        "{{\"driverMode\":{},\"hasContainer\":{}}}",
        read.driver_mode, read.has_container
    )
}

/// What a file is, as a page of text.
///
/// The framing line comes first because every line under it rests on that claim: it is
/// [`Stream::status`] plus how much of the file the walk accounted for. The `needs` line
/// ends the report, because it is the one that says what this build cannot do.
#[must_use]
pub fn info(stream: &Stream<'_>, scene: &Scene<'_>, data_size: usize) -> String {
    let timeline = Timeline::new(scene);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "header   {} of {} bytes, first record at 0x{:08x}",
        preview(stream.header.name),
        stream.header.size,
        stream.header.first_record_offset(),
    );
    let _ = writeln!(
        out,
        "framing  {}, {} of {data_size} bytes read, {} records, {} resync(s)",
        stream.status().as_str(),
        stream.end(),
        stream.records().len(),
        stream.resyncs().len(),
    );
    let _ = writeln!(
        out,
        "level    {}, {}.",
        scene.level,
        level_words(scene.level),
    );
    match scene.document.size {
        Some(size) => {
            let _ = writeln!(
                out,
                "page     {} x {} px, which is {} x {} in units of 1/16 px",
                size.width_px(),
                size.height_px(),
                size.width,
                size.height,
            );
        }
        None => out.push_str("page     never declared, no 'I' record\n"),
    }
    if let Some([red, green, blue]) = scene.document.colour {
        let _ = writeln!(out, "colour   #{red:02x}{green:02x}{blue:02x} from 'Z'");
    }
    if let Some([first, second]) = scene.document.brush {
        let _ = writeln!(
            out,
            "brush    {first:#06x} {second:#06x} from 'B', what they select is unresolved",
        );
    }
    let _ = writeln!(
        out,
        "time     {} pages, {} frames, {}",
        scene.pages.len(),
        timeline.frames.len(),
        duration(timeline.total_cs)
    );
    let longest = timeline
        .frames
        .iter()
        .map(|frame| frame.hold_cs)
        .max()
        .unwrap_or(0);
    let _ = writeln!(
        out,
        "holds    longest {}, {} gated, a gated frame adds nothing to the clock",
        duration(longest),
        timeline
            .frames
            .iter()
            .filter(|frame| !frame.time_advances())
            .count(),
    );
    let _ = writeln!(out, "objects  {}", object_census(scene));
    if scene.dropped.total() > 0 {
        let _ = writeln!(
            out,
            "dropped  {}: {} with no target, {} with an unresolved source, {} rejected, {} \
             with an unknown group, {} with short flag runs, {} with short continuations, {} \
             this build does not model",
            scene.dropped.total(),
            scene.dropped.no_target,
            scene.dropped.unresolved_source,
            scene.dropped.rejected,
            scene.dropped.unknown_group,
            scene.dropped.short_flag_runs,
            scene.dropped.short_continuations,
            scene.dropped.unmodelled,
        );
    }
    if !scene.resources.is_empty() {
        let _ = writeln!(
            out,
            "files    {} declared, {} carried inline by a 'b'",
            scene.resources.len(),
            scene
                .resources
                .iter()
                .filter(|file| file.blob.is_some())
                .count(),
        );
    }
    let _ = writeln!(out, "needs    {}", need_census(scene));
    out
}

/// What `'V`' set, said as the reads this build has to adjust for.
///
/// Every clause is one of [`Level`]'s predicates, so the report cannot claim a level does
/// something the core has not already decided from the dispatcher's own comparison.
fn level_words(level: Level) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !level.is_supported() {
        parts.push("'V' would have refused it");
    }
    if level.remaps_command_codes() {
        parts.push("a 'D' code is remapped before dispatch");
    }
    if level.swaps_record_indices() {
        parts.push(
            "an 'R' takes its source from payload[0] and its splice position from the \
                    attribute",
        );
    } else {
        parts.push(
            "an 'R' takes its source from the attribute and its position from \
                    payload[0]",
        );
    }
    if level.patches_fill_alpha() {
        parts.push("'X' overwrites the second colour's alpha with the first's");
    }
    if level.repacks_line_style() {
        parts.push("'t' re-packs its bits into the shape byte");
    }
    if level.old_level_record_sets_level() {
        parts.push("a 'v' record would set the level itself");
    }
    if level.runs_legacy_frame_pass() {
        parts.push("the evaluator runs the legacy frame pass");
    }
    if level.marks_objects_legacy() {
        parts.push("every object starts flagged legacy");
    }
    if level.computes_cast_corners() {
        parts.push("an 'A' cast's corners come from its three angles");
    } else {
        parts.push("an 'A' cast keeps whatever corners its record carried");
    }
    parts.join(", ")
}

/// Every page and every frame, one line each.
///
/// The two columns that look like they should agree and do not are the reason this report
/// exists: page `j` carries the duration frame `j` is held for and the objects frame
/// `j + 1` draws, because the first `'P`' stamps its duration on the host's own node
/// instead of allocating a second one (`functions/0x10004d50.c:141-161`,
/// `docs/format/timeline.md` §2).
#[must_use]
pub fn pages(scene: &Scene<'_>) -> String {
    let timeline = Timeline::new(scene);
    let mut out = String::new();
    out.push_str("page  hold     closed  objects\n");
    for page in &scene.pages {
        let hold = format!("{}cs", page.duration_cs);
        let _ = writeln!(
            out,
            "{:>4}  {:<7}  {:<5}  {}",
            page.number,
            hold,
            page.closed,
            page.objects.end - page.objects.start,
        );
        if let Some(comment) = page.comment {
            let _ = writeln!(out, "      label {}", preview(comment));
        }
    }
    out.push_str("frame start      hold      gate  objects  pages\n");
    for frame in &timeline.frames {
        let start = format!("{}cs", frame.start_cs);
        let hold = format!("{}cs", frame.hold_cs);
        let _ = writeln!(
            out,
            "{:>5}  {:<10}  {:<8}  {:>4}  {:>7}  {}..{}",
            frame.index,
            start,
            hold,
            frame.gate,
            frame.objects.end - frame.objects.start,
            frame.pages.start,
            frame.pages.end,
        );
    }
    out
}

/// One line per record, in file order.
#[must_use]
pub fn records(stream: &Stream<'_>, level: Level) -> String {
    let mut out = String::new();
    for entry in stream.records() {
        out.push_str(&record(entry, level));
        out.push('\n');
    }
    out
}

/// One record as a line: offset, tag, attribute, payload length, what it says.
#[must_use]
pub fn record(entry: &Record<'_>, level: Level) -> String {
    format!(
        "0x{:08x}  {:<4} attr {:#04x}  {:>5}B  {}",
        entry.offset,
        display_tag(entry.tag),
        entry.attr,
        entry.body.len(),
        summary(entry, level)
    )
}

/// What a record's bytes mean, as one clause: the fields [`Body`] holds, phrased for a
/// person, and never a field the decoder did not read.
///
/// [`Body`]: evan_format::Body
#[must_use]
pub fn summary(entry: &Record<'_>, level: Level) -> String {
    match Body::decode(entry) {
        Body::Level { level, .. } => format!("format level {level}"),
        Body::PageSize {
            width_px,
            height_px,
            ..
        } => format!(
            "page size {width_px} x {height_px} px, which the file stores as {} x {} \
             sixteenths like every other coordinate",
            u32::from(width_px) * crate::SIXTEENTHS,
            u32::from(height_px) * crate::SIXTEENTHS,
        ),
        Body::Brush { first, second, .. } => format!("'B' pair {first:#06x} {second:#06x}"),
        Body::PageColour {
            selector, colour, ..
        } => match selector {
            1 => format!(
                "page colour #{:02x}{:02x}{:02x}",
                colour[0], colour[1], colour[2]
            ),
            other => format!("'Z' selector {other}, nothing written"),
        },
        Body::EndPage { low, .. } => format!("end page, {}cs", u16::from(low)),
        Body::Label(label) => format!("label {}", preview(label)),
        Body::File { kind, name, .. } => format!("file kind {kind} {}", preview(name)),
        Body::FilePlaceholder => ("file declared here, its bytes in the 'b'").to_string(),
        Body::Colours { fill0, fill1, pen } => format!(
            "colours fill {} {} pen {}, pen style byte {:#04x}",
            colour(fill0),
            colour(fill1),
            colour(pen),
            pen.a
        ),
        Body::Colour2 {
            selector,
            colour: paint,
            ..
        } => match paint {
            Some(paint) => format!("colour {selector} {}", colour(paint)),
            None => format!("'$' selector {selector}, no colour read"),
        },
        Body::GradientPoints { points, .. } => {
            format!("gradient reference points {}", point_list(&points))
        }
        Body::String { index, text, .. } => format!("string slot {index} {}", preview(text)),
        Body::Hinting(hinting) => {
            let mut out = format!(
                "hinting abiu {:#04x} box {:#04x}",
                hinting.abiu, hinting.box_flags
            );
            if let Some(metrics) = hinting.metrics() {
                let _ = write!(
                    out,
                    ", height {} width {} leading {} kern {}",
                    metrics.height, metrics.width, metrics.external_leading, metrics.kern
                );
            }
            out
        }
        Body::PointFlags(flags) => format!("point flags {}", hex(flags)),
        Body::Link { count, .. } => format!("link {count} steps back"),
        Body::Vector { link, points, .. } => {
            format!("polyline link {link} {}", point_list(&points))
        }
        Body::Translated(moved) => format!(
            "copy translated {},{} from object {}",
            moved.x,
            moved.y,
            moved.source(level)
        ),
        Body::CopyFromPayload { source, .. } => format!("copy of object {source}"),
        Body::CopyFromAttribute(_) => format!("copy of object {}", entry.attr),
        Body::Text { link, rect, text } => {
            format!("text link {link} box {} {}", rectangle(rect), preview(text))
        }
        Body::Graph { link, points, .. } => {
            format!("motion graph link {link} {}", point_list(&points))
        }
        Body::Cast(cast) => format!(
            "cast link {} count {} base {} angles {},{},{}",
            cast.link, cast.count, cast.base, cast.phi, cast.theta, cast.psi
        ),
        Body::Command(command) => {
            let mut out = match command.para() {
                Some(para) => format!(
                    "command {:#04x} rect {}, para {para}",
                    command.code_for(level),
                    rectangle(command.rect)
                ),
                None => format!(
                    "command {:#04x} rect {}",
                    command.code_for(level),
                    rectangle(command.rect)
                ),
            };
            if !command.args.is_empty() {
                let _ = write!(
                    out,
                    ", {} tail bytes {}",
                    command.args.len(),
                    hex(command.args)
                );
            }
            out
        }
        Body::Ghost { link, .. } => format!(
            "placeholder into list {}, link {link}",
            list_of_attr(entry.attr)
        ),
        Body::Member { link, value, .. } => format!("member link {link} value {value}"),
        Body::NoFields([]) => format!("attribute value {:#04x}", entry.attr),
        Body::NoFields(rest) => format!(
            "attribute value {:#04x}, {} bytes carried untouched",
            entry.attr,
            rest.len()
        ),
        Body::Ignored(_) => "no handler, changes nothing".to_string(),
        Body::Resource { size, blob } => format!(
            "inline resource: {size} declared, {} carried, first bytes {}",
            blob.len(),
            hex(blob.get(0..4).unwrap_or_default())
        ),
        Body::Raw(rest) => format!("no fields read, {} bytes carried", rest.len()),
    }
}

/// A record's decoded fields exactly as the decoder holds them.
///
/// This is [`Body`]'s own `Debug`: nothing added, nothing dropped, so a bug in [`summary`]
/// can always be checked against it.
///
/// [`Body`]: evan_format::Body
#[must_use]
pub fn record_body(entry: &Record<'_>) -> String {
    format!("{:?}", Body::decode(entry))
}

/// One frame's plan as a page of text: the two lists the draw path walks, then what the
/// host has to do.
#[must_use]
pub fn plan(plan: &FramePlan<'_>) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "frame {}   start {}cs   hold {}   {}cs into it",
        plan.frame,
        plan.start_cs,
        duration(plan.hold_cs),
        plan.elapsed_cs
    );
    let _ = writeln!(out, "hidden {}   cut links {}", plan.hidden, plan.cut_links);
    let _ = writeln!(out, "draw list, {} items", plan.items.len());
    for (number, entry) in plan.items.iter().enumerate() {
        let _ = writeln!(out, "{number:>5}  {}", item(entry));
    }
    let _ = writeln!(out, "side list, {} items", plan.side.len());
    for (number, entry) in plan.side.iter().enumerate() {
        let _ = writeln!(out, "{number:>5}  {}", item(entry));
    }
    let _ = writeln!(out, "events, {}", plan.events.len());
    for entry in &plan.events {
        let _ = writeln!(out, "       {}", event(entry));
    }
    out
}

/// One item: what the pair walk made of one object, and what the blend will draw.
#[must_use]
pub fn item(item: &Item<'_>) -> String {
    let mut out = format!(
        "{:<11} named={:<5} drawn={:<5} toward={:<5} {:<11} weight {:>4} toward/{} drawn",
        role_name(item.role),
        item.named.index,
        item.drawn.index,
        item.toward.index,
        pair_name(item.pair),
        item.weights.toward(),
        item.weights.drawn(),
    );
    let _ = write!(out, ", {} points", item.points().len());
    if item.pair == PairFlag::Pair {
        if let Some(bounds) = item.bounds() {
            let _ = write!(out, " blended {}", rectangle(bounds));
        }
    }
    if let Some((fill, second, pen)) = item.colours() {
        let _ = write!(
            out,
            ", fill {} {}, pen {}",
            colour(fill),
            colour(second),
            colour(pen)
        );
    }
    if let Some(word) = item.drawn.style_word() {
        let _ = write!(out, ", pen width {word}");
    }
    if let Some(text) = item.drawn.text() {
        let _ = write!(out, ", text {}", preview(text));
    }
    if let Some(graph) = item.graph {
        let _ = write!(out, ", graph obj#{}", graph.index);
    }
    if let Some(need) = item.needs() {
        let _ = write!(out, ", needs {}", need_name(need));
    }
    out
}

/// One event, as a host would be told about it.
#[must_use]
pub fn event(entry: &PlayerEvent<'_>) -> String {
    match entry {
        PlayerEvent::FrameShown { frame, hold_cs } => {
            format!("frame-shown {frame}, held {}", duration(*hold_cs))
        }
        PlayerEvent::Labelled { text } => format!("labelled {}", preview(text)),
        PlayerEvent::Command {
            object,
            code,
            argument,
        } => format!(
            "command {code:#04x} on obj#{object}{}, and what it does is unresolved",
            argument.map_or_else(String::new, |para| format!(" para {para}"))
        ),
        PlayerEvent::Resource { kind, name, .. } => {
            format!("resource kind {kind} {}", preview(name))
        }
    }
}

/// How many objects a scene holds, by the list the dispatcher filed them on.
fn object_census(scene: &Scene<'_>) -> String {
    let parts: Vec<String> = list_census(scene)
        .iter()
        .map(|(list, count)| format!("{list}={count}"))
        .collect();
    let raw = scene
        .objects
        .iter()
        .filter(|object| object.raw_kind.is_some())
        .count();
    if raw == 0 {
        return format!("{} total, {}", scene.objects.len(), parts.join(" "));
    }
    format!(
        "{} total, {} ({} with a kind byte a 'D' code wrote over)",
        scene.objects.len(),
        parts.join(" "),
        raw
    )
}

/// Objects per list, in [`List::ALL`]'s order, for the text and JSON reports alike.
pub fn list_census(scene: &Scene<'_>) -> Vec<(&'static str, usize)> {
    List::ALL
        .iter()
        .map(|list| {
            (
                list_name(*list),
                scene
                    .objects
                    .iter()
                    .filter(|object| object.list == *list)
                    .count(),
            )
        })
        .collect()
}

/// How many objects each unresolved need accounts for.
fn need_census(scene: &Scene<'_>) -> String {
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    for (_, need) in scene.unresolved() {
        let name = need_name(need);
        match counts.iter_mut().find(|(at, _)| *at == name) {
            Some(entry) => entry.1 += 1,
            None => counts.push((name, 1)),
        }
    }
    if counts.is_empty() {
        return "nothing, every object is drawable from what this build knows".to_string();
    }
    counts.sort_unstable();
    counts
        .iter()
        .map(|(name, count)| format!("{name}={count}"))
        .collect::<Vec<String>>()
        .join(" ")
}

/// What the pair block's flag is called in a report.
#[must_use]
pub fn pair_name(flag: PairFlag) -> &'static str {
    match flag {
        PairFlag::Unresolved => "unresolved",
        PairFlag::Drawn => "drawn-only",
        PairFlag::Toward => "toward-only",
        PairFlag::Pair => "pair",
    }
}

/// A role, in the words the reports and the render backend share.
#[must_use]
pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Shape => "shape",
        Role::Text => "text",
        Role::Rect => "rect",
        Role::Effect => "effect",
        Role::Cast => "cast",
        Role::Overlay => "overlay",
        Role::Graph => "graph",
        Role::Points => "points",
        Role::Member => "member",
        Role::Placeholder => "placeholder",
        Role::Unmodelled => "unmodelled",
    }
}

/// What a part the recovery has not finished is called.
#[must_use]
pub fn need_name(need: Needs) -> &'static str {
    match need {
        Needs::CastCorners => "cast-corners",
        Needs::CommandMeaning => "command-meaning",
        Needs::MotionTable => "motion-table",
    }
}

fn list_name(list: List) -> &'static str {
    match list {
        List::Commands => "commands",
        List::Text => "text",
        List::Vectors => "vectors",
        List::Graphs => "graphs",
        List::Casts => "casts",
        List::Members => "members",
    }
}

/// The list a `'G`' attribute selects, or the attribute itself when it selects none.
fn list_of_attr(attr: u8) -> String {
    match attr {
        0 => "commands".to_string(),
        1 => "text".to_string(),
        2 => "vectors".to_string(),
        3 => "graphs".to_string(),
        4 => "casts".to_string(),
        5 => "members".to_string(),
        other => format!("none, {other:#04x} is not a list"),
    }
}

/// A tag as a report shows it, with the two that are not printable spelled out.
#[must_use]
pub fn display_tag(tag: u8) -> String {
    match tag {
        TAG_END => "'ff'".to_string(),
        TAG_BINARY => "'b'".to_string(),
        other if other.is_ascii_graphic() => String::from(char::from(other)),
        other => format!("<{other:02x}>"),
    }
}

fn rectangle(rect: Rect) -> String {
    format!(
        "{},{},{},{} left,top,right,bottom",
        rect.left, rect.top, rect.right, rect.bottom
    )
}

/// A point list as `n [x,y …]`, in the unit the file stores - sixteenths of a pixel - and
/// truncated to three points so a record line stays one line.
///
/// The unit is the format's own, and no report of this project converts it: see [`point`].
fn point_list(points: &Points<'_>) -> String {
    if points.is_empty() {
        return "none".to_string();
    }
    let shown: Vec<String> = points.iter().take(3).map(|at| point(&at)).collect();
    if points.len() <= 3 {
        return format!("{} [{}]", points.len(), shown.join(" "));
    }
    format!("{} [{}] ..", points.len(), shown.join(" "))
}
