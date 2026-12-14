# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Tests for the semantic layer (:mod:`eva.decoder`).

Each test names a field the plug-in writes or a clamp it applies, with the
address of the code that does it; ``docs/format/records.md`` carries the same
citations in prose.

    python -m unittest discover -s tests
"""

from __future__ import annotations

import glob
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(
    os.path.abspath(__file__))), "src"))

from eva import decoder  # noqa: E402
from eva.decoder import decode_pages, decode_record, name_for, pen_style  # noqa: E402
from eva.reader import Record, parse  # noqa: E402

SAMPLES = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                       "research", "samples")
LEVEL = 0x101                       # what the 9VAe samples declare
BOX = b"\x00\x00\x00\x00\x00\x00\x00\x00"      # eight zero bytes: a zero rect


def one(tag: str, attr: int, payload: bytes = b"", level: int = LEVEL):
    """Decode a single record at a chosen format level."""
    stream = parse(b"#\x0aEVA-Sharp " + bytes([ord(tag), attr]) + payload
                   + b"\xff\x00")
    return decode_record(stream.records[0], level)


def raw(tag: str, attr: int, payload: bytes = b"", level: int = LEVEL):
    """Decode a record with fewer bytes than its attribute declares.

    The plug-in reads fixed field widths whatever the attribute byte says, so it
    runs past such a record's own bytes into the following record.  ``parse``
    cannot tokenize that, so this builds the record directly; the decoder is
    expected to report the overrun, not fail.
    """
    return decode_record(Record(offset=0, tag=ord(tag), attr=attr,
                                payload=payload), level)


def fields(tag: str, attr: int, payload: bytes = b"", level: int = LEVEL):
    return one(tag, attr, payload, level).fields


class LevelTest(unittest.TestCase):
    def test_V_carries_the_level_and_its_hex_form(self):
        got = fields("V", 2, b"\x01\x10")
        self.assertEqual(got["level"], 0x0110)
        self.assertEqual(got["hex"], "0x0110")

    def test_a_high_byte_above_0x100_is_the_error_minus_six(self):
        out = one("V", 2, b"\x02\x00")
        self.assertTrue(any("-6" in note for note in out.notes), out.notes)

    def test_lowercase_v_is_the_level_only_below_level_two(self):
        self.assertEqual(fields("v", 1, level=1)["attr"], 1)
        out = one("v", 3, level=LEVEL)
        self.assertTrue(any("page byte" in note for note in out.notes), out.notes)


class PageTest(unittest.TestCase):
    def test_duration_is_the_attribute_in_the_high_byte(self):
        # 0x10006110.c:741-756: doc+0x12a4 = attr * 0x100 + payload[0] cs.
        self.assertEqual(fields("P", 0, b"\x64")["duration_cs"], 100)
        self.assertEqual(fields("P", 1, b"\x00")["duration_cs"], 256)
        self.assertEqual(fields("P", 0, b"\xff")["duration_cs"], 255)

    def test_the_duration_is_clamped_at_32000(self):
        out = one("P", 126, b"\x00")
        self.assertEqual(out.fields["duration_cs"], 32000)
        self.assertTrue(any("clamped" in note for note in out.notes), out.notes)

    def test_a_zero_duration_is_called_out(self):
        out = one("P", 0, b"\x00")
        self.assertEqual(out.fields["duration_cs"], 0)
        self.assertTrue(any("zero duration" in note for note in out.notes),
                        out.notes)

    def test_decode_pages_splits_on_P_and_keeps_the_sticker(self):
        blob = (b"#\x0aEVA-Sharp"
                + b"V\x02\x01\x10"
                + b"S\x05abcde" + b"P\x00\x64"
                + b"w\x30" + b"L\x01\x00\x00\x10\x00\x20\x00" + b"P\x00\xc8"
                + b"\xff\x00")
        pages = decode_pages(parse(blob))
        self.assertEqual(len(pages), 2)
        self.assertEqual(pages[0].duration, 100)
        self.assertEqual(pages[0].seconds, 1.0)
        self.assertEqual(pages[0].comment_text, "abcde")
        self.assertEqual(pages[1].duration, 200)
        self.assertEqual(pages[1].objects, [ord("L")])
        self.assertEqual(pages[0].objects, [])
        self.assertEqual(pages[1].tags()[ord("w")], 1)


class ColourTest(unittest.TestCase):
    """difc: 'X' = attr + 11 bytes = fill0 RGBA, fill1 RGBA, pen RGBA."""

    def test_the_three_colour_refs_and_the_pen_style(self):
        payload = bytes.fromhex("22334455 66778899 aabbccdd 010203ff".replace(" ", ""))
        got = fields("X", 0x11, payload[:11])
        self.assertEqual(got["fill0"], "#112233")       # attr is its first byte
        self.assertEqual(got["fill0_a"], 0x44)
        self.assertEqual(got["fill1"], "#556677")
        self.assertEqual(got["pen"], "#99aabb")
        self.assertEqual(got["pen_a"], 0xCC)
        self.assertEqual(got["pen_style"], "PS_DOT")

    def test_pen_style_bands_come_from_difc(self):
        for value, name in ((0, "PS_SOLID"), (25, "PS_SOLID"), (26, "PS_DASH"),
                            (76, "PS_DASH"), (77, "PS_DASHDOTDOT"),
                            (127, "PS_DASHDOTDOT"), (128, "PS_DASHDOT"),
                            (178, "PS_DASHDOT"), (179, "PS_DOT"),
                            (229, "PS_DOT"), (230, "PS_NULL"), (255, "PS_NULL")):
            self.assertEqual(pen_style(value), name, value)

    def test_a_short_X_is_reported_not_raised(self):
        out = raw("X", 0x11, b"\x01\x02")
        self.assertTrue(out.notes, out.notes)

    def test_the_colour2_selector_names_its_target(self):
        self.assertEqual(fields("$", 5, b"\x00\x11\x22\x33\x44")["what"],
                         "shadow colour")
        self.assertEqual(fields("$", 5, b"\x01\x11\x22\x33\x44")["what"],
                         "box pen colour")

    def test_gradient_points_are_named_gp0_to_gp3(self):
        payload = bytes.fromhex("000a 0014 001e 0028 0032 003c 0046 0050"
                                .replace(" ", ""))
        got = fields("K", len(payload), payload)
        self.assertEqual(got["gp0"], (10, 20))
        self.assertEqual(got["gp3"], (70, 80))
        self.assertFalse(any("gp2 is derived" in note for note in
                             one("K", len(payload), payload).notes))

    def test_two_points_leave_gp2_and_gp3_derived(self):
        out = one("K", 8, bytes.fromhex("000a0014001e0028"))
        self.assertEqual(out.fields["gp1"], (30, 40))
        self.assertNotIn("gp2", out.fields)
        self.assertTrue(any("gp2 is derived" in note for note in out.notes),
                        out.notes)


class VectorTest(unittest.TestCase):
    def test_points_are_signed_and_reported_in_pixels(self):
        got = fields("L", 2, b"\x00\x00" + b"\x12\x34\x80\x01" + b"\x00\x00\x00\x00")
        self.assertEqual(got["count"], 2)
        self.assertEqual(got["first"], (0x1234, -32767))
        self.assertEqual(got["px"], "291.25,-2047.94")

    def test_a_missing_point_is_reported(self):
        out = raw("L", 3, b"\x00\x00\x00\x01\x00\x02")
        self.assertTrue(any("points present" in note for note in out.notes),
                        out.notes)

    def test_R_names_the_source_and_the_place_it_splices_in(self):
        # From level 2 the attribute is the splice position and p[0] the source
        # object (`0x10006110.c:773-790`, `0x100040d0.c:24-45`).
        got = fields("R", 3, b"\x02\x12\x34\x00\x64")
        self.assertEqual(got["position"], 3)
        self.assertEqual(got["source"], "#2 from the newest")
        self.assertEqual(got["x"], 0x1234)
        self.assertEqual(got["y"], 100)

    def test_below_level_two_the_two_index_sources_swap(self):
        got = fields("R", 3, b"\x02\x12\x34\x00\x64", level=1)
        self.assertEqual(got["position"], 2)
        self.assertEqual(got["source"], "#3 from the newest")

    def test_copies_read_their_source_from_different_places(self):
        # 'F'/'U' take a b16 from the payload, 's'/'u' the attribute byte.
        self.assertEqual(fields("F", 2, b"\x00\x05")["source"], "#5 from the newest")
        self.assertEqual(fields("s", 5)["source"], "#5 from the newest")
        out = one("F", 6, b"\x00\x05")
        self.assertTrue(any("2-byte source index" in note for note in out.notes),
                        out.notes)

    def test_a_copy_positions_itself_by_the_attribute(self):
        self.assertEqual(fields("s", 4)["position"], 4)


class StyleTest(unittest.TestCase):
    def test_line_style_bits(self):
        self.assertEqual(fields("t", 0x02 | 0x20)["style"], "closed|brush-normal")
        self.assertEqual(fields("t", 0)["style"], "plain")

    def test_below_level_0x90_the_plug_in_repacks_the_bits(self):
        out = one("t", 0x02, level=0x80)
        self.assertTrue(any("stored as 0xe2" in note for note in out.notes),
                        out.notes)

    def test_width_is_a_stored_unit_and_a_pixel_value(self):
        got = fields("w", 48)
        self.assertEqual(got["width"], 48)
        self.assertEqual(got["px"], 3.0)

    def test_gradient_direction_reports_the_bit_replacement(self):
        got = fields("d", 7)
        self.assertEqual(got["direct"], 7)
        self.assertIn("also", got)
        self.assertTrue(any("stores 0" in note for note in one("d", 11).notes))

    def test_font_family_and_text_options_are_named(self):
        self.assertEqual(fields("f", 2)["family"], "FF_SWISS")
        self.assertEqual(fields("o", 1)["box"], "text-shadow")

    def test_margin_is_clamped(self):
        self.assertEqual(fields("e", 0)["margin"], 0)
        self.assertEqual(fields("e", 0x10)["margin"], 16)
        self.assertEqual(fields("e", 0xFF)["margin"], 250)

    def test_reuse_names_the_shape_it_copies_from(self):
        self.assertEqual(fields("r", 3)["source"], 3)


class HintingTest(unittest.TestCase):
    def test_abiu_and_box_bits_follow_difc(self):
        payload = bytes.fromhex("3009001800c8fffe0064" "020000000000000000")[:11]
        got = fields("H", 11, payload)
        self.assertEqual(got["align"], "bold|italic")
        self.assertEqual(got["box"], "box-brush|box-pen")
        self.assertEqual(got["height"], 24)
        self.assertEqual(got["width"], 200)

    def test_out_of_range_metrics_are_reported(self):
        out = one("H", 11, b"\x00\x00\x7f\xf0" + b"\x00" * 7)
        self.assertTrue(any("height" in note for note in out.notes), out.notes)

    def test_bytes_past_difc_form_are_read_only_when_they_exist(self):
        self.assertNotIn("shape_again", fields("H", 11, b"\x00" * 11))
        out = one("H", 13, b"\x00" * 13)
        self.assertIn("shape_again", out.fields)
        self.assertTrue(any("past difc" in note for note in out.notes), out.notes)


class TextTest(unittest.TestCase):
    def test_the_box_then_the_string(self):
        payload = (b"\x00\x00" + b"\x00\x00\x00\x00" + b"\x00\x64\x00\x64"
                   + "abc".encode("cp932"))
        got = fields("T", len(payload), payload)
        self.assertEqual(got["link"], 0)
        self.assertEqual(got["right"], 100)
        self.assertEqual(got["bottom"], 100)
        self.assertEqual(got["text"], "abc")

    def test_shift_jis_is_decoded_and_stops_at_a_nul(self):
        payload = b"\x00" + "こんにちは".encode("cp932") + b"\x00tail"
        self.assertEqual(fields("J", len(payload), payload)["text"], "こんにちは")

    def test_the_sticker_label_is_raw_bytes(self):
        self.assertEqual(fields("S", 3, b"abc")["label"], b"abc")


class CastTest(unittest.TestCase):
    def test_angles_use_1440000_units_per_turn_above_level_0x91(self):
        raw = (1440000).to_bytes(4, "big")
        payload = b"\x00" * 0x15 + raw + b"\x00" * 8
        self.assertTrue(fields("A", 0x21, payload, level=0x101)["phi"]
                        .startswith("360.00"))

    def test_below_level_0x91_the_unit_is_1_8192_of_a_degree(self):
        # `FUN_100043f0` multiplies by (pi/180)/8192 below the split, not by
        # 2pi/8192: the old scale counts *degrees*, so a turn is 2 949 120 and the
        # modern 1 440 000 is only 175.78 degrees on the old one.
        def phi(raw: int) -> str:
            payload = b"\x00" * 0x15 + raw.to_bytes(4, "big") + b"\x00" * 8
            return fields("A", 0x21, payload, level=0x0F)["phi"]

        self.assertTrue(phi(8192).startswith("1.00"), phi(8192))
        self.assertTrue(phi(1440000).startswith("175.78"), phi(1440000))

    def test_a_short_cast_is_reported(self):
        out = one("A", 4, b"\x00" * 4)
        self.assertTrue(any("33 payload bytes" in note for note in out.notes),
                        out.notes)

    def test_the_link_and_field_names_follow_difc(self):
        got = fields("A", 0x21, b"\x00" * 0x21)
        for name in ("link", "count", "base", "motion_attr", "max_layer",
                     "x1", "y1", "r", "wd", "hd", "phi", "theta", "psi"):
            self.assertIn(name, got, name)


class CommandTest(unittest.TestCase):
    def test_the_code_sits_at_payload_ten(self):
        payload = b"\x00\x00" + BOX + b"\x21" + b"\x00\x01\x00\x02"
        got = fields("D", len(payload), payload)
        self.assertTrue(got["cmd"].startswith("0x21"), got["cmd"])
        self.assertIn("datum", got["cmd"])

    def test_a_timed_jump_parses_seconds_into_centiseconds(self):
        payload = b"\x00" * 10 + b"\x0d" + b"1.25 MySticker"
        got = fields("D", len(payload), payload)
        self.assertEqual(got["value"], "1.25 = 125 cs")
        self.assertEqual(got["target"], "MySticker")

    def test_the_jump_delay_is_clamped(self):
        payload = b"\x00" * 10 + b"\x0d" + b"900 later"
        self.assertEqual(fields("D", len(payload), payload)["value"],
                         "900 = 32000 cs")

    def test_codes_below_level_one_are_remapped(self):
        payload = b"\x00" * 10 + b"\x09" + b"\x00\x01"
        self.assertTrue(fields("D", 13, payload, level=0)["cmd"]
                        .startswith("0x06"))
        self.assertTrue(fields("D", 13, payload, level=2)["cmd"]
                        .startswith("0x09"))

    def test_code_24_builds_nothing(self):
        out = one("D", 13, b"\x00" * 10 + b"\x24" + b"\x00\x01")
        self.assertTrue(any("no object is built" in note for note in out.notes),
                        out.notes)

    def test_a_command_too_short_for_a_code_is_reported(self):
        out = one("D", 4, b"\x00" * 4)
        self.assertTrue(any("too short" in note for note in out.notes), out.notes)

    def test_an_image_command_reports_its_rectangle_and_file(self):
        payload = (b"\x00\x00" + (0).to_bytes(2, "big") + (-100).to_bytes(2, "big", signed=True)
                   + (200).to_bytes(2, "big") + (300).to_bytes(2, "big")
                   + b"\x16" + b"\x00\x02")
        got = fields("D", len(payload), payload)
        self.assertEqual((got["left"], got["top"], got["right"], got["bottom"]),
                         (0, -100, 200, 300))
        self.assertEqual(got["para"], 2)
        self.assertIn("para-th file", one("D", len(payload), payload).notes[-1])


class StateTest(unittest.TestCase):
    def test_page_size_reports_both_units(self):
        got = fields("I", 4, b"\x02\x00\x01\x00")
        self.assertEqual(got["width_px"], 512)
        self.assertEqual(got["height_px"], 256)
        self.assertEqual(got["units"], "8192x4096 (1/16 px)")

    def test_the_brush_forms_are_told_apart(self):
        got = fields("B", 5, b"\x00\x02\x00\x04\x00")
        self.assertEqual(got["brush"], "BS_HATCHED")
        self.assertEqual(got["hatch"], "HS_CROSS")
        self.assertNotIn("brush", fields("B", 4, b"\x00\x24\x01\x00"))

    def test_the_page_colour_is_a_hex_triplet(self):
        got = fields("Z", 4, b"\x01\x11\x22\x33")
        self.assertEqual(got["colour"], "#112233")
        self.assertEqual(got["selector"], 1)

    def test_an_external_file_names_its_type(self):
        payload = b"\x04next.eva\x00"
        self.assertEqual(fields("O", len(payload), payload)["file"], "next.eva")
        self.assertTrue(fields("O", 0)["file"].startswith("(inline"))

    def test_a_link_reports_how_far_back_it_reaches(self):
        self.assertEqual(fields("!", 4, b"\x00\x00\x00\x03")["count"], 3)


class ResourceTest(unittest.TestCase):
    def test_the_inline_blob_is_described_by_its_own_header(self):
        dots = bytes(4 * 2 * 2)
        blob = (b"\xff\xffN\x00" + (31 + len(dots)).to_bytes(4, "big")
                + bytes(8) + b"\x00\x02" + b"\x00\x02" + bytes(19) + dots)
        got = fields("b", 1, blob)
        self.assertEqual(got["size"], 31 + 16)
        self.assertEqual(got["width"], 2)
        self.assertEqual(got["height"], 2)
        self.assertEqual(got["format"], ("the plug-in's own bitmap: 31-byte "
                                         "header plus 4 bytes per pixel"))

    def test_a_blob_that_is_not_a_flat_bitmap_is_said_so(self):
        blob = (b"\xff\xffN\x00" + (40).to_bytes(4, "big")
                + bytes(8) + b"\x00\x04" + b"\x00\x04" + bytes(32))
        out = one("b", 0, blob)
        self.assertTrue(any("opaque" in note for note in out.notes), out.notes)


class UnknownTagTest(unittest.TestCase):
    def test_the_reason_a_tag_is_ignored_is_part_of_its_name(self):
        self.assertEqual(name_for(0x6A).role, "ignored")
        self.assertIn("no handler", name_for(0x6A).meaning)
        self.assertIn("unused", name_for(ord("M")).meaning)
        self.assertIn("producer", name_for(0x23).meaning)

    def test_digit_tags_clear_the_current_object(self):
        self.assertEqual(name_for(0x30).role, "state")
        self.assertIn("apply to nothing", name_for(0x39).meaning)

    def test_every_named_tag_has_a_role_we_print(self):
        for tag, info in decoder.TAGS.items():
            self.assertTrue(info.name, f"tag {tag:#04x}")
            self.assertIn(info.role, {"state", "object", "attribute", "resource"},
                          info.name)


class CorpusTest(unittest.TestCase):
    """Nothing here is synthetic: the 14 samples must survive the decoder."""

    def files(self):
        return sorted(glob.glob(os.path.join(SAMPLES, "*.eva")))

    def test_there_is_a_corpus(self):
        self.assertGreater(len(self.files()), 5)

    def test_every_record_decodes_without_an_exception(self):
        seen = 0
        for path in self.files():
            with open(path, "rb") as handle:
                stream = parse(handle.read())
            for record in stream.records:
                decode_record(record, stream.version)
                seen += 1
        self.assertGreater(seen, 8000)

    def test_page_durations_stay_inside_the_plug_in_limit(self):
        for path in self.files():
            with open(path, "rb") as handle:
                for page in decode_pages(parse(handle.read())):
                    self.assertLessEqual(page.duration, 32000, path)
                    self.assertGreaterEqual(page.duration, 0, path)

    def test_vector_points_stay_inside_the_coordinate_limit(self):
        for path in self.files():
            with open(path, "rb") as handle:
                stream = parse(handle.read())
            for record in stream.find(ord("L")):
                for index in range(record.attr):
                    self.assertLessEqual(abs(record.s16(2 + index * 4)), 32000,
                                         f"{path} point {index}")


if __name__ == "__main__":
    unittest.main()
