// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! Device-free renderings of an EVA scene: text for a person at a terminal, JSON
//! for a program, and SVG for a browser.
//!
//! > EVA / Extended Vector Animation is a format introduced by Sharp; this
//! > project is an independent implementation and is not affiliated with or
//! > endorsed with Sharp.
//!
//! [`evan_format`] answers what a file *is*; this crate answers what it *looks
//! like* and what a host should be told about it. The boundary is deliberate:
//! nothing here opens a file, reads a clock or touches a device. Every public
//! function takes core types and returns a `String` a caller can write anywhere,
//! which is why the same function serves the command line, a wasm host and a
//! test.
//!
//! ## Two rules
//!
//! * **Still no floating point.** A render backend is where a project usually
//!   starts multiplying by a scale factor, and the plug-in never did: its
//!   coordinates are integers in sixteenths of a pixel, so every pixel
//!   coordinate has an exact finite decimal expansion and this crate emits that
//!   instead of a float ([`coordinate`], computed with integers because
//!   `0.0625 * 10 000 == 625`). A backend that scaled with `f32` would disagree
//!   with this one in the last digit of a third of the points in a file, and a
//!   test could not tell which of them is wrong.
//! * **Bytes stay bytes.** Text bodies are Shift-JIS and no cp932 table is
//!   compiled in here, so a rendering names the bytes rather than guessing at
//!   them: [`preview`] for a human, [`hex`] for a machine. A viewer that *can*
//!   decode cp932 should substitute its own text at the last step; the `data-*`
//!   attributes [`svg`] writes carry the bytes it needs to do that.
//!
//! ## What this crate refuses to draw
//!
//! [`svg`] emits only what the recovered draw path actually confirms, and says so
//! rather than filling in: the hatched and two-colour fill (`functions/0x1001ea80.c:64`-`:66`),
//! the gradient forms of a kind-9 effect, and the curve sampler shared with the
//! motion-graph table (`FUN_10001c30`, whose output buffer Ghidra cannot square
//! with the 0x20a-byte item at `functions/0x1000d130.c:48`-`:50`) are all reported
//! as [`evan_format::Needs`] on the element instead of being approximated. The
//! rule that decides any of these is the one in the core: unresolved means an
//! input the caller supplies or a `Needs`, never a guess.
//!
//! ## One report, two doors
//!
//! [`text`], [`json`] and [`svg`] turn one reading into three shapes. [`edit`] is the same argument
//! about a different question: it holds the single report a patch gets, so that the lines a terminal
//! prints about a splice and the `"problems"` a page branches on come from one run over one file
//! rather than two runs over two readings of it. What a patch *means* stays in the core
//! ([`evan_format::edit`]), and so do the sentences it is refused with - this module adds only what a
//! run can say about bytes it actually handled.
//!
//! [`evan_format`]: evan_format

#![no_std]

extern crate alloc;

pub mod check;
pub mod edit;
pub mod json;
pub mod svg;
pub mod text;

use alloc::format;
use alloc::string::String;
use alloc::string::ToString;
use core::fmt::Write as _;

use evan_format::body::Colour;

/// Sixteenths of a pixel per pixel.
const SIXTEENTHS: u32 = 16;

/// Ten thousand, so one sixteenth is an exact integer here.
const DECIMALS: u32 = 10_000;

/// A coordinate in the unit the format stores - sixteenths of a pixel - as the
/// exact decimal this project renders it as.
///
/// The plug-in never scaled a coordinate: `'I`' declares the page in pixels and
/// stores it shifted left by four so that one unit is `1/16` of a pixel
/// ([`evan_format::PageSize`]), and every point is in that unit. So the decimal
/// expansion terminates in four digits at most, and this computes it without a
/// float - which matters as much for the tests as for the output, because a
/// golden file written from `f32` would carry rounding noise nobody could
/// attribute.
///
/// A coordinate the caller has already widened - a blended point, a page extent -
/// goes through [`sixteenths`], which is this function with its body widened to
/// `i32`.
///
/// ```
/// assert_eq!(evan_view::coordinate(16), "1");
/// assert_eq!(evan_view::coordinate(8), "0.5");
/// assert_eq!(evan_view::coordinate(1), "0.0625");
/// assert_eq!(evan_view::coordinate(-20), "-1.25");
/// ```
///
/// [`evan_format::PageSize`]: evan_format::PageSize
#[must_use]
pub fn coordinate(value: i16) -> String {
    sixteenths(i32::from(value))
}

/// A widened coordinate as the same exact decimal [`coordinate`] gives.
///
/// ```
/// assert_eq!(evan_view::sixteenths(8), "0.5");
/// assert_eq!(evan_view::sixteenths(-20), "-1.25");
/// ```
#[must_use]
pub fn sixteenths(value: i32) -> String {
    let magnitude = value.unsigned_abs();
    let whole = magnitude / SIXTEENTHS;
    let rest = magnitude % SIXTEENTHS;
    let mut out = String::new();
    if value < 0 {
        out.push('-');
    }
    let _ = write!(out, "{whole}");
    if rest != 0 {
        // `rest * 10_000 / 16` is exact: 16 divides 10 000, so no possible
        // remainder needs more than the four digits it produces.
        let fraction = rest * DECIMALS / SIXTEENTHS;
        let _ = write!(out, ".{fraction:04}");
        while out.ends_with('0') {
            out.pop();
        }
    }
    out
}

/// One point as the pair of integers the file holds, `x,y`.
///
/// Every output of this crate spells a coordinate this way, in the unit the format stores,
/// and none of them converts: a drawing whose `viewBox` is in sixteenths and a report whose
/// numbers are the file's bytes have to be the same numbers, or a person comparing the two
/// is comparing two different claims. [`coordinate`] is for the px readings a report labels
/// as px - a page's size, an SVG's `width` - where the format itself spoke in pixels.
#[must_use]
pub fn point(point: &evan_format::body::Point) -> String {
    format!("{},{}", point.x, point.y)
}

/// A colour reference as `#rrggbb`, ignoring its fourth byte.
///
/// The three bytes are red, green and blue in that order: the plug-in passes the
/// group to `CreateSolidBrush` with the bytes in the same bit positions and
/// `COLORREF` is `0x00BBGGRR` (`functions/0x1001a340.c:20`-`:27`, agreed by
/// `difc`; `docs/draw-path.md` §1 has the argument). Ignoring the fourth byte is
/// the plug-in's own behaviour on the solid path, where the alpha byte is masked
/// off before the brush is made and read separately afterwards
/// (`functions/0x1001a340.c:20`, `functions/0x100137d0.c:183`), so a renderer
/// that turned it into `fill-opacity` here would draw shapes the original never
/// made transparent. It travels as a `data-*` attribute instead - see [`svg`].
#[must_use]
pub fn colour(colour: Colour) -> String {
    format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b)
}

/// A text body as far as a project without a cp932 table can print it.
///
/// Printable ASCII comes back in quotes and unchanged; anything else comes back
/// as `<sjis:…>` with the file's own bytes in hex, because a question mark or a
/// guessed kana would both destroy the one fact that matters - what the bytes
/// were. See [`hex`] for the machine-readable form a decoder starts from.
#[must_use]
pub fn preview(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "\"\"".to_string();
    }
    if bytes
        .iter()
        .all(|byte| byte.is_ascii_graphic() || *byte == b' ')
    {
        let mut out = String::from("\"");
        for byte in bytes {
            match byte {
                b'"' | b'\\' => {
                    out.push('\\');
                    out.push(*byte as char);
                }
                other => out.push(*other as char),
            }
        }
        out.push('"');
        return out;
    }
    format!("<sjis:{}>", hex(bytes))
}

/// Bytes as lowercase hex, no separators.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Writes `text` as XML text or attribute content, escaping the five characters
/// that would otherwise end the element or the attribute.
pub fn xml_escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
}

/// Writes `text` as a JSON string literal, with the two escapes that matter here.
///
/// The bodies this crate prints are either printable ASCII or a hex string, so
/// the only characters that can need escaping are `"` and `\`; control bytes are
/// emitted as the `\u00xx` form so a decoder never sees a raw control character
/// inside a literal.
pub fn json_escape(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            other if (other as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", other as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// The centisecond duration as the report prints it: `300cs (3.0s)`.
///
/// The seconds are integers with one decimal, because the unit is a hundredth and
/// a second decimal would be a digit nobody measured.
#[must_use]
pub fn duration(cs: i32) -> String {
    let magnitude = cs.unsigned_abs();
    let whole = magnitude / 100;
    let tenths = magnitude % 100 / 10;
    let sign = if cs < 0 { "-" } else { "" };
    format!("{cs}cs ({sign}{whole}.{tenths}s)")
}

#[cfg(test)]
mod tests {
    use super::{coordinate, duration, hex, json_escape, point, preview, sixteenths, xml_escape};
    use alloc::string::String;
    use evan_format::body::Point;

    #[test]
    fn a_coordinate_is_the_exact_decimal_of_a_sixteenth() {
        assert_eq!(coordinate(0), "0");
        assert_eq!(coordinate(16), "1");
        assert_eq!(coordinate(160), "10");
        assert_eq!(coordinate(8), "0.5");
        assert_eq!(coordinate(4), "0.25");
        assert_eq!(coordinate(1), "0.0625");
        assert_eq!(coordinate(15), "0.9375");
        assert_eq!(coordinate(-20), "-1.25");
        assert_eq!(coordinate(i16::MIN), "-2048");
        assert_eq!(coordinate(i16::MAX), "2047.9375");
    }

    #[test]
    fn a_coordinate_never_carries_a_trailing_zero() {
        for value in -400i16..400 {
            let text = coordinate(value);
            assert!(
                !text.ends_with('.') && !text.ends_with(".0"),
                "{value} rendered as {text}"
            );
            if let Some((_, fraction)) = text.split_once('.') {
                assert!(!fraction.ends_with('0'), "{value} rendered as {text}");
                assert!(fraction.len() <= 4, "{value} rendered as {text}");
            }
        }
    }

    #[test]
    fn a_point_is_the_two_integers_the_file_holds() {
        // No conversion, in either direction: this is the number that went into the
        // register, and a drawing's viewBox is in the same unit.
        assert_eq!(point(&Point { x: 32, y: -8 }), "32,-8");
        assert_eq!(point(&Point { x: 0, y: 32_767 }), "0,32767");
    }

    #[test]
    fn a_widened_coordinate_matches_the_narrow_one() {
        for value in -4096i32..4096 {
            let wide = sixteenths(value);
            if i16::try_from(value).is_ok() {
                assert_eq!(wide, coordinate(value as i16), "{value}");
            }
            assert!(!wide.ends_with('.'), "{value} rendered as {wide}");
        }
        assert_eq!(sixteenths(i32::from(i16::MAX) * 2), "4095.875");
    }

    #[test]
    fn printable_text_survives_and_the_rest_is_named_by_its_bytes() {
        assert_eq!(preview(b""), "\"\"");
        assert_eq!(preview(b"title 1"), "\"title 1\"");
        // The quoted form has to stay quotable, so the two bytes that would end it
        // come back escaped.
        assert_eq!(preview(b"a\"b"), "\"a\\\"b\"");
        assert_eq!(preview(b"a\\b"), "\"a\\\\b\"");
        assert_eq!(preview(&[0x82u8, 0xa0, 0x62]), "<sjis:82a062>");
        assert_eq!(hex(&[0x82, 0xa0]), "82a0");
    }

    #[test]
    fn the_two_escapes_reach_the_two_languages() {
        let mut xml = String::new();
        xml_escape(&mut xml, "a<b>&\"c'");
        assert_eq!(xml, "a&lt;b&gt;&amp;&quot;c&apos;");

        let mut json = String::new();
        json_escape(&mut json, "a\"b\\c\u{1}");
        assert_eq!(json, "\"a\\\"b\\\\c\\u0001\"");
    }

    #[test]
    fn a_duration_says_the_unit_it_is_in() {
        assert_eq!(duration(100), "100cs (1.0s)");
        assert_eq!(duration(150), "150cs (1.5s)");
        assert_eq!(duration(0), "0cs (0.0s)");
        assert_eq!(duration(-50), "-50cs (-0.5s)");
    }
}
