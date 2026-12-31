"""Runs a command and draws what it prints as an SVG image of a terminal.

Usage: python terminal_svg.py OUT.svg COMMAND [ARGUMENT ...]
       python terminal_svg.py OUT.svg --keys KEYS COMMAND [ARGUMENT ...]

The text is the real output. With --keys the command gets a terminal of its own,
the keys are typed one by one, and the image shows the last screen. That works
on Windows and needs the packages pywinpty and pyte.

Only what whatgrew prints is understood: the colours 31 to 33, bold and dim.
Bars become rectangles, since block characters leave gaps in many fonts.
"""

import re
import shutil
import subprocess
import sys
import time
import unicodedata
from html import escape
from pathlib import Path

CELL, LINE, FONT, PAD, TOP = 8.4, 21, 14, 22, 46
CLASSES = {"1": "bold", "2": "dim", "31": "more", "32": "less", "33": "warn"}
EIGHTHS = " ▏▎▍▌▋▊▉█"
HEIGHTS = " ▁▂▃▄▅▆▇█"
COLUMNS, ROWS = 100, 28

STYLE = """
.back { fill: #ffffff; stroke: #d0d7de } .dot { fill: #d0d7de }
text { font: 14px ui-monospace, "Cascadia Mono", "SF Mono", Menlo, Consolas,
  "DejaVu Sans Mono", monospace; white-space: pre }
text, rect { fill: #1f2328 }
.bold { font-weight: 600 } .dim { fill: #656d76 } .warn { fill: #9a6700 }
.more { fill: #cf222e } .less { fill: #1a7f37 }
@media (prefers-color-scheme: dark) {
  .back { fill: #0d1117; stroke: #30363d } .dot { fill: #30363d }
  text, rect { fill: #e6edf3 } .dim { fill: #8d96a0 } .warn { fill: #d29922 }
  .more { fill: #ff7b72 } .less { fill: #3fb950 }
}
"""


def main():
    out, command = Path(sys.argv[1]), sys.argv[2:]
    if command[0] == "--keys":
        lines = screen(command[1], command[2:])
    else:
        done = subprocess.run(command, check=True, stdout=subprocess.PIPE, encoding="utf-8")
        shown = [Path(command[0]).stem, *(a for a in command[1:] if a != "--color=always")]
        lines = [f"\x1b[2m>\x1b[0m {' '.join(shown)}", "", *done.stdout.rstrip().splitlines()]

    # Blocks above the axis of a chart stand on each other, other bars do not.
    axis = next((row for row, line in enumerate(lines) if "▲" in line), 0)
    body, columns = [], 0
    for row, line in enumerate(lines):
        column = 0
        for style, text in runs(line):
            column = draw(body, row, column, style, text, row < axis)
        columns = max(columns, column)

    width, height = columns * CELL + 2 * PAD, len(lines) * LINE + TOP + PAD - 8
    dots = "".join(f'<circle class="dot" cx="{PAD + 5 + i * 18}" cy="21" r="5"/>' for i in range(3))
    label = escape(re.sub("\x1b\\[[0-9;]*m", "", "\n".join(lines)))
    svg = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0f}" height="{height:.0f}" '
        f'viewBox="0 0 {width:.0f} {height:.0f}" role="img">',
        f"<title>{label}</title><style>{STYLE}</style>",
        f'<rect class="back" x="0.5" y="0.5" width="{width - 1:.0f}" height="{height - 1:.0f}" rx="8"/>',
        dots,
        *body,
        "</svg>",
    ]
    out.write_text("\n".join(svg) + "\n", encoding="utf-8", newline="\n")


def screen(keys, command):
    """The last screen of an interactive program, as lines with colour codes."""
    import pyte
    import winpty

    class Screen(pyte.Screen):
        """pyte does not know dim text. Nothing here is italic, so that stands in."""

        def select_graphic_rendition(self, *codes, **options):
            # After 38 or 48 the numbers belong to a colour.
            if not {38, 48} & set(codes):
                codes = [c for code in codes for c in {2: [3], 22: [22, 23]}.get(code, [code])]
            super().select_graphic_rendition(*codes, **options)

    seen = Screen(COLUMNS, ROWS)
    stream = pyte.Stream(seen)
    program = winpty.PTY(COLUMNS, ROWS)
    path = shutil.which(command[0]) or command[0]
    program.spawn(path, cmdline=" " + subprocess.list2cmdline(command[1:]))

    def watch():
        """Reads until nothing new has come for a while."""
        quiet = time.monotonic()
        while time.monotonic() - quiet < 1.5:
            text = program.read(blocking=False)
            if text:
                stream.feed(text)
                quiet = time.monotonic()
            time.sleep(0.02)

    watch()
    for key in keys:
        program.write(key)
        watch()
    lines = [coded(seen.buffer[row]) for row in range(ROWS)]
    program.write("q")
    return lines


def coded(row):
    """One line of the screen with a colour code wherever the style changes."""
    import pyte

    # Programs may also name the same colours by their place among 256.
    colors = {"red": "31", "green": "32", "brown": "33"}
    colors |= {pyte.graphics.FG_BG_256[i]: str(30 + i) for i in (1, 2, 3)}
    out, last = "", None
    for column in range(COLUMNS):
        char = row[column]
        codes = ["1"] * char.bold + ["2"] * char.italics + [colors.get(char.fg, "")]
        code = ";".join(filter(None, codes)) or "0"
        out += char.data if code == last else f"\x1b[{code}m{char.data}"
        last = code
    return out


def runs(line):
    """Splits a line into pieces of one style."""
    style = ""
    for part in re.split("(\x1b\\[[0-9;]*m)", line):
        if part.startswith("\x1b"):
            style = " ".join(CLASSES.get(code, "") for code in part[2:-1].split(";")).strip()
        elif part:
            yield style, part


def draw(body, row, column, style, text, chart):
    """Adds one piece and returns the column after it."""
    top = TOP + row * LINE
    # Words stay apart, so that each starts in its column with any font.
    for part in re.findall(r"[▏▎▍▌▋▊▉█]+|▁+|▂+|▃+|▄+|▅+|▆+|▇+|[─━]+|(?:[^ ▏▎▍▌▋▊▉█▁▂▃▄▅▆▇─━]| (?! ))+| +", text):
        cells = sum(2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in part)
        x = PAD + column * CELL
        if part[0] in EIGHTHS[1:] and not chart:
            size = sum(EIGHTHS.index(c) for c in part) / 8 * CELL
            body.append(
                f'<rect class="{style}" x="{x:.1f}" y="{top + 4}" width="{size:.1f}" height="11"/>'
            )
        elif part[0] in HEIGHTS[1:]:
            size = HEIGHTS.index(part[0]) / 8 * LINE
            body.append(
                f'<rect class="{style}" x="{x:.1f}" y="{top - 1 + LINE - size:.1f}" '
                f'width="{cells * CELL:.1f}" height="{size:.1f}"/>'
            )
        elif part.strip():
            kind = f' class="{style}"' if style else ""
            body.append(
                f'<text{kind} x="{x:.1f}" y="{top + FONT}" textLength="{cells * CELL:.1f}" '
                f'lengthAdjust="spacingAndGlyphs">{escape(part)}</text>'
            )
        column += cells
    return column


if __name__ == "__main__":
    main()
