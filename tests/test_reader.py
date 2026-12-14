# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Tests for the EVA record tokenizer (:mod:`eva.reader`).

The framing rules under test are the ones recovered from the plug-in's
``FUN_10006110`` (see ``docs/format/framing.md``); every expected length here is a
claim about ``npeva32.dll`` Ver. 2.81 as much as about this code.

    python -m unittest discover -s tests
"""

from __future__ import annotations

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(
    os.path.abspath(__file__))), "src"))

from eva import reader  # noqa: E402
from eva.reader import Record, parse  # noqa: E402


def record(tag: int, attr: int, payload: bytes = b"") -> bytes:
    """One record as it appears on disk: tag, attr, then LENGTH bytes."""
    return bytes([tag, attr]) + payload


def file_of(*body: bytes) -> bytes:
    """A whole file: the ``#`` header, the records, then the 0xff terminator."""
    return b"#\x0aEVA-Sharp " + b"".join(body) + b"\xff\x00"


class HeaderTest(unittest.TestCase):
    def test_magic_length_and_first_offset(self):
        stream = parse(file_of(record(ord("V"), 2, b"\x01\x01")))
        self.assertEqual(stream.header.size, 10)
        self.assertEqual(stream.header.name, "EVA-Sharp ")
        self.assertEqual(stream.header.first_record_offset, 12)
        self.assertEqual(stream.records[0].offset, 12)

    def test_a_longer_producer_name_pushes_the_records_out(self):
        data = b"#\x07EVA9VAe" + record(ord("V"), 2, b"\x01\x01") + b"\xff\x00"
        stream = parse(data)
        self.assertEqual(stream.header.size, 7)
        self.assertEqual(stream.header.first_record_offset, 9)
        self.assertEqual(stream.records[0].offset, 9)

    def test_missing_magic_is_an_error(self):
        with self.assertRaises(reader.EVAError):
            parse(b"@ABCDEFGH" + b"\xff\x00")

    def test_magic_that_is_not_eva_is_an_error(self):
        with self.assertRaises(reader.EVAError):
            parse(b"#\x03PNG\xff\x00")


class LengthTest(unittest.TestCase):
    """Each branch of the plug-in's length table (framing.md)."""

    def size_of(self, tag: int, attr: int, filler = 0) -> int:
        data = file_of(record(tag, attr, bytes([filler]) * 40))
        return parse(data).records[0].size

    def test_explicit_length_entries(self):
        for tag, expected in ((ord("F"), 4), (ord("G"), 4), (ord("U"), 4),
                              (ord("P"), 3), (ord("R"), 7), (ord("X"), 13)):
            self.assertEqual(self.size_of(tag, 6), expected, f"tag {tag:c}")

    def test_V_and_I_take_their_length_from_the_attribute(self):
        # Writers use attr 2 for 'V' and 4 for 'I'; the plug-in has no fixed
        # entry for either, so a longer attribute is carried, not truncated.
        self.assertEqual(self.size_of(ord("V"), 2), 4)
        self.assertEqual(self.size_of(ord("I"), 4), 6)
        self.assertEqual(self.size_of(ord("V"), 6), 8)

    def test_vector_length_is_points_times_four_plus_two(self):
        for points in (0, 1, 4, 20):
            data = file_of(record(ord("L"), points, b"\x00" * (points * 4 + 2)))
            rec = parse(data).records[0]
            self.assertEqual(rec.size, points * 4 + 4)
            self.assertEqual(len(rec.body), points * 4 + 2)

    def test_uppercase_default_is_the_attribute(self):
        rec = parse(file_of(record(ord("K"), 8, b"\x11" * 8))).records[0]
        self.assertEqual(rec.size, 10)
        self.assertEqual(rec.body, b"\x11" * 8)

    def test_lowercase_tags_carry_no_payload(self):
        for tag in b"tqryzadeofcijg":
            rec = parse(file_of(record(tag, 0x40) + b"junk")).records[0]
            self.assertEqual(rec.size, 2, f"tag {tag:c}")
            self.assertEqual(rec.attr, 0x40)
            self.assertEqual(rec.body, b"")

    def test_unknown_uppercase_tag_uses_the_attribute(self):
        rec = parse(file_of(record(ord("M"), 3, b"abc"))).records[0]
        self.assertEqual(rec.size, 5)
        self.assertEqual(rec.body, b"abc")


class EmbeddedResourceTest(unittest.TestCase):
    def test_the_inline_length_wins_over_the_attribute(self):
        blob = b"\xff\xffN\x00" + (5).to_bytes(4, "big") + b"hello"
        data = file_of(record(ord("b"), 4, blob) + record(ord("w"), 0x30))
        first, second = parse(data).records[:2]
        self.assertEqual(first.tag, ord("b"))
        self.assertEqual(first.body, blob)
        self.assertEqual(first.size, 10 + 5)
        self.assertEqual(second.tag, ord("w"))
        self.assertEqual(second.offset, 12 + 15)

    def test_a_bad_inline_magic_is_an_error(self):
        blob = b"\xff\xffX\x00" + (1).to_bytes(4, "big") + b"a"
        with self.assertRaises(reader.EVAError):
            parse(file_of(record(ord("b"), 1, blob)))

    def test_a_truncated_inline_blob_is_an_error(self):
        blob = b"\xff\xffN\x00" + (99).to_bytes(4, "big") + b"a"
        with self.assertRaises(reader.TruncatedError):
            parse(file_of(record(ord("b"), 1, blob)))


class FramingEdgeTest(unittest.TestCase):
    def test_zero_bytes_resync_one_byte_at_a_time(self):
        data = file_of(b"\x00\x00", record(ord("V"), 2, b"\x01\x01"))
        stream = parse(data)
        self.assertEqual(stream.resyncs, [12, 13])
        self.assertEqual(stream.records[0].tag, ord("V"))
        self.assertEqual(stream.records[0].offset, 14)

    def test_ff_ends_the_stream_and_consumes_its_attribute_byte(self):
        data = file_of(record(ord("P"), 0, b"\x64"))
        stream = parse(data)
        self.assertEqual(stream.status, "end")
        self.assertEqual(stream.end, len(data))

    def test_no_terminator_is_a_truncation(self):
        with self.assertRaises(reader.TruncatedError):
            parse(b"#\x0aEVA-Sharp " + record(ord("V"), 2, b"\x01\x01"))

    def test_a_short_payload_is_a_truncation(self):
        with self.assertRaises(reader.TruncatedError):
            parse(b"#\x0aEVA-Sharp " + record(ord("X"), 0xFF, b"\x00" * 4))

    def test_version_follows_the_V_record(self):
        self.assertEqual(parse(file_of(record(ord("V"), 2, b"\x01\x10"))).version,
                         0x0110)

    def test_version_is_zero_without_a_V_record(self):
        self.assertEqual(parse(file_of(record(ord("w"), 16))).version, 0)


class RecordAccessorsTest(unittest.TestCase):
    def setUp(self):
        self.rec = Record(offset=0x10, tag=ord("L"), attr=2,
                          payload=b"\x12\x34\x80\x01\xff")

    def test_big_endian_reads(self):
        self.assertEqual(self.rec.u16(0), 0x1234)
        self.assertEqual(self.rec.s16(2), -32767)
        self.assertEqual(self.rec.u8(4), 0xFF)

    def test_cstr_stops_at_the_nul(self):
        rec = Record(offset=0, tag=ord("J"), attr=5, payload=b"\x00abc\0def")
        self.assertEqual(rec.cstr(1), "abc")

    def test_out_of_range_raises(self):
        with self.assertRaises(IndexError):
            self.rec.u16(4)

    def test_size_and_end(self):
        self.assertEqual(self.rec.size, 7)
        self.assertEqual(self.rec.end, 0x17)

    def test_find_by_tag(self):
        stream = parse(file_of(record(ord("X"), 0xFF, b"\x00" * 11),
                               record(ord("w"), 48),
                               record(ord("t"), 2)))
        self.assertEqual([r.offset for r in stream.find(ord("w"))], [0x19])
        self.assertEqual(stream.find(ord("T")), [])


if __name__ == "__main__":
    unittest.main()
