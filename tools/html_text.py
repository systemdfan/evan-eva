# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Strip HTML to readable text so a prior-art page can be read without a browser.

    python tools/html_text.py research/prior-art/difc/struct.html > research/prior-art/difc/struct.txt

Table cells are separated by " | " and a row ends with a newline, which keeps the
opcode tables in the difc pages legible.
"""

import html
import sys
from html.parser import HTMLParser


class Text(HTMLParser):
    SKIP = {"script", "style"}
    BLOCK = {"p", "div", "tr", "li", "br", "table", "h1", "h2", "h3", "h4"}

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.out: list[str] = []
        self.skip = 0
        self.row: list[str] = []

    def handle_starttag(self, tag, attrs):
        if tag in self.SKIP:
            self.skip += 1
        elif tag == "td" or tag == "th":
            self.row.append("")
        elif tag in self.BLOCK:
            self.flush()

    def handle_endtag(self, tag):
        if tag in self.SKIP and self.skip:
            self.skip -= 1
        elif tag in self.BLOCK:
            self.flush()

    def handle_data(self, data):
        if self.skip:
            return
        text = " ".join(data.split())
        if not text:
            return
        if self.row:
            self.row[-1] = (self.row[-1] + " " + text).strip()
        else:
            self.out.append(text)

    def flush(self):
        cells = [c for c in self.row if c]
        if cells:
            self.out.append(" | ".join(cells))
        self.row = []

    def text(self) -> str:
        self.flush()
        lines = []
        for line in self.out:
            if line == "" and lines and lines[-1] == "":
                continue
            lines.append(line)
        return "\n".join(lines) + "\n"


def main(paths: list[str]) -> int:
    """Write each page beside itself as ``<name>.txt`` (UTF-8, no console)."""
    import os

    for path in paths:
        with open(path, encoding="utf-8", errors="replace") as handle:
            parser = Text()
            parser.feed(handle.read())
        out = os.path.splitext(path)[0] + ".txt"
        with open(out, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(parser.text())
        print(f"{out}  {os.path.getsize(out)} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
