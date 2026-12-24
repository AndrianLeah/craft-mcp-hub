"""Makes the mockup of the control panel's next look, panel.figcraft, from nothing.

    python docs/mockups/panel.py <work folder>

As landing.py, whose helpers it uses, it writes one script of FigCraft commands per phase into the work
folder and runs them with figcraft-cli, without a window. The words, sizes and made-up apps are the
panel's own (src/bin/crafthub-panel: theme.rs, band.rs, overview.rs, model.rs, demo.rs).

What is drawn here is only what egui draws: flat shapes, lines, text, pictures, and bands of small
triangles for what narrows (the arms) or has a wavy edge (the band). `Arm`, `water` and `Map` are the
measures to bring into the panel's code.
Pages: Foundations, Components, Versions (the shapes to choose from), Screens and States. It also makes
panel-motion.html, the first version moving, from panel-motion.template, and a picture of each of the last
three pages.
"""

import base64
import json
import math
import random
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

import landing
from landing import FONT, HERE, INK, IVORY, JADE, ROOT, R, Sketch

LIGHT, DARK = "Light", "Dark"

# name: (light, dark, what it is for). From theme.rs; "new" marks what the panel doesn't have yet.
COLOURS = {
    "sky": (JADE, "#0C3325", "The band; in the dark, the landing's night (new)"),
    "sky-soft": ("#179463", "#144634", "Tabs and buttons on the band"),
    "on-sky": (INK, IVORY, "Text on the band"),
    "on-sky-soft": ("#0A3022", "#A9C2B2", "Second text on the band"),
    "moon": ("#CFE6D9", JADE, "The moon behind the octopus (new)"),
    "go": (INK, JADE, "The band's main button"),
    "on-go": (IVORY, INK, "Text on it"),
    "tab": (IVORY, IVORY, "The tab that is open"),
    "on-tab": (INK, INK, "Text on it"),
    "sky-alert": ("#A32F2A", "#E07A73", "The dot of what needs you, on the band"),
    "foam": ("#CDC4AF", "#34322D", "The strokes on the water (new)"),
    "window": (IVORY, "#121211", "The window"),
    "surface": ("#E6DFD0", "#1C1B19", "Cards"),
    "lit": ("#F7F4EC", "#262522", "A card under the pointer"),
    "field": ("#F7F4EC", "#0B0B0C", "Fields"),
    "button": ("#D7CFBC", "#2A2926", "Buttons"),
    "line": ("#D3CBB9", "#2C2B28", "Rules and the scroll bar"),
    "strong": (INK, IVORY, "Names"),
    "text": ("#24221E", "#CFC9BC", "Text"),
    "muted": ("#575349", "#A39E92", "Second lines"),
    "caption": ("#656057", "#918D82", "Headings of groups"),
    "jade": (JADE, JADE, "Main buttons"),
    "on-jade": (INK, INK, "Text on them"),
    "jade-text": ("#0E6E4B", "#3CC48F", "Working, ready, links"),
    "wash": ("#CFE6D9", "#12291F", "Turn on, notices"),
    "amber": ("#B7791F", "#E3B341", "Dots of what waits for you"),
    "amber-text": ("#85560D", "#E3B341", "Text of what waits for you"),
    "amber-tile": ("#EEDFC0", "#26210F", "Card of what waits for you"),
    "red-text": ("#9E302B", "#E07A73", "Text of what failed"),
    "red-tile": ("#EED8CD", "#2A1714", "Card of what failed"),
}
# The words that must read on each fill.
READS = [("on-sky", "sky"), ("on-sky-soft", "sky"), ("on-sky", "sky-soft"), ("on-go", "go"), ("on-tab", "tab"), ("on-jade", "jade"),
         *((word, ground) for word in ("strong", "text", "muted", "caption", "jade-text") for ground in ("window", "surface")),
         ("jade-text", "wash"), ("strong", "wash"), ("muted", "wash"), ("text", "button"), ("amber-text", "amber-tile"), ("strong", "amber-tile"),
         ("red-text", "red-tile"), ("strong", "red-tile"), ("amber-text", "surface"), ("text", "field"), ("strong", "field"), ("caption", "field")]

# name: size, line, tracking, use. egui's own font, as today.
TYPE = {
    "Headline": (28, 34, 0, "What is going on, in one sentence"),
    "Headline small": (23, 28, 0, "The same in a small window"),
    "Figure": (30, 34, 0, "The numbers on the band"),
    "Name": (15.5, 20, 0, "Apps and assistants"),
    "Body": (13.5, 18, 0, "The band's second line, tabs, buttons"),
    "Line": (12.5, 16, 0, "What an app or an assistant is doing"),
    "Caption": (11, 14, 1.2, "Headings of groups"),
}

APPS = {ident: (name, colour, what["en"]) for ident, name, colour, what in landing.APPS}
ASSISTANTS = {ident: (name, colour) for ident, name, colour in landing.ASSISTANTS}
CC, CD, CX, CU, VS = "claude-code", "claude-desktop", "codex", "cursor", "vs-code"
WORKING, IDLE, FAILED = 1, 0, -1


# ---------------------------------------------------------------- the drawing: arms and water


def bent(p0, p1, p2, p3, n=44):
    """A curve through its two ends, as points."""
    out = []
    for i in range(n + 1):
        t, u = i / n, 1 - i / n
        out.append(tuple(u ** 3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t ** 3 * d for a, b, c, d in zip(p0, p1, p2, p3)))
    return out


def curled(at, heading, radius, side, turns=0.95, n=26):
    """The tip: it goes on from `at`, closing in on itself."""
    out, (x, y), step = [], at, radius * turns * math.tau * 0.62 / n
    for i in range(1, n + 1):
        heading += side * step / (radius * (1 - 0.74 * i / n))
        x += math.cos(heading) * step
        y += math.sin(heading) * step
        out.append((x, y))
    return out


class Arm:
    """A line that narrows from its root to its tip, as the strip the panel draws."""

    def __init__(self, points, root, tip, power=0.85):
        self.points, self.run = points, [0.0]
        for a, b in zip(points, points[1:]):
            self.run.append(self.run[-1] + math.dist(a, b))
        self.half = [(tip + (root - tip) * (1 - s / self.run[-1]) ** power) / 2 for s in self.run]
        self.normals = []
        for i in range(len(points)):
            a, b = points[max(0, i - 1)], points[min(len(points) - 1, i + 1)]
            d = math.dist(a, b) or 1
            self.normals.append((-(b[1] - a[1]) / d, (b[0] - a[0]) / d))

    def outline(self):
        left = [(x + n[0] * h, y + n[1] * h) for (x, y), n, h in zip(self.points, self.normals, self.half)]
        right = [(x - n[0] * h, y - n[1] * h) for (x, y), n, h in zip(self.points, self.normals, self.half)]
        return left + right[::-1]

    def suckers(self, side, start=0.0):
        out, at = [], start + 5
        while at < self.run[-1]:
            i = next(j for j, s in enumerate(self.run) if s >= at)
            h = self.half[i]
            if h < 1.5:
                break
            (x, y), n = self.points[i], self.normals[i]
            out.append((x + n[0] * h * 0.4 * side, y + n[1] * h * 0.4 * side, h * 0.36))
            at += h * 1.5
        return out


def closed(points):
    return "M" + " L".join(f"{x:.2f} {y:.2f}" for x, y in points) + " Z"


def opened(points):
    return "M" + " L".join(f"{x:.2f} {y:.2f}" for x, y in points)


def discs(circles):
    """Several circles as one path."""
    k = 0.5523
    return " ".join(f"M{x + r:.2f} {y:.2f} C{x + r:.2f} {y + k * r:.2f} {x + k * r:.2f} {y + r:.2f} {x:.2f} {y + r:.2f} C{x - k * r:.2f} {y + r:.2f} {x - r:.2f} {y + k * r:.2f} {x - r:.2f} {y:.2f} "
                    f"C{x - r:.2f} {y - k * r:.2f} {x - k * r:.2f} {y - r:.2f} {x:.2f} {y - r:.2f} C{x + k * r:.2f} {y - r:.2f} {x + r:.2f} {y - k * r:.2f} {x + r:.2f} {y:.2f} Z" for x, y, r in circles)


def water(x, level, calm=None):
    """The band's lower edge at `x`: small waves, calm around the octopus."""
    rise = 3.6 * math.sin(x / 52) + 1.8 * math.sin(x / 21 + 1)
    if calm is not None:
        near = min(1.0, max(0.0, (abs(x - calm) - 62) / 70))
        rise *= near * near * (3 - 2 * near)
    return level + rise


# ---------------------------------------------------------------- the made-up apps


def app(ident, state, line, chats=(), action=None, graph="Busy", note=None):
    name, colour, what = APPS[ident]
    return {"id": ident, "name": note or name, "state": state, "line": line, "chats": list(chats), "action": action, "graph": graph, "what": what}


SCENES = {
    "main": {
        "headline": "3 assistants are working in 3 apps", "sub": "WordCraft isn\u2019t added to Codex yet and PdfCraft isn\u2019t working.",
        "numbers": (3, 8, 2), "look": "At what needs you",
        "assistants": [(CC, "working in 2 apps"), (CD, "working in 1 app"), (CX, "working in 1 app")],
        "apps": [app("photocraft", "Working", "Working", [(CC, 1), (CD, 1), (CX, 0)]),
                 app("figcraft", "Idle", "Idle", [(CC, 0), (CD, 0)], graph="Earlier"),
                 app("solidcraft", "Working", "Working", [(CX, 1)], graph="Steady"),
                 app("wordcraft", "Not added", "Not added to Codex yet", [(CC, 1)], "Add to Codex"),
                 app("pdfcraft", "Not working", "Not working", [(CC, -1)], "Restart")],
        "ready": ["vectorcraft"], "off": ["lightcraft"],
    },
    "many": {
        "headline": "5 assistants are working in 11 apps", "sub": "FigCraft in its window isn\u2019t working.", "numbers": (11, 22, 1), "look": "At what needs you",
        "assistants": [(CC, "working in 5 apps"), (CD, "working in 2 apps"), (CU, "working in 2 apps"), (VS, "working in 1 app"), (CX, "working in 3 apps")],
        "apps": [app("photocraft", "Working", "Working", [(CC, 1), (CD, 1), (CU, 0)]), app("vectorcraft", "Working", "Working", [(CC, 1), (VS, 0)], graph="Steady"),
                 app("filmcraft", "Working", "Working", [(CX, 1)]), app("lightcraft", "Library", "Library: Holidays 2026 \u00b7 idle", [(CD, 0)], "Release"),
                 app("pdfcraft", "Working", "Working", [(CC, 1), (CX, 0)]), app("effectcraft", "Working", "Working", [(VS, 1)], graph="Steady"),
                 app("designcraft", "Working", "Working", [(CC, 0), (CU, 1)], graph="Earlier"), app("figcraft", "Working", "Working", [(CC, 1), (CX, 1)]),
                 app("figcraft", "Not working", "Not working, in its window", [(CD, -1)], "Restart"), app("wordcraft", "Working", "Working", [(CD, 1), (VS, 0)]),
                 app("soundcraft", "Idle", "Idle", [(CU, 0)], graph="Earlier"), app("deckcraft", "Working", "Working", [(CC, 1)], graph="Steady"),
                 app("gridcraft", "Working", "Working", [(CX, 1), (CD, 0)]), app("solidcraft", "Working", "Working", [(CU, 1)], graph="Steady")],
        "ready": ["anicraft"], "off": ["cadcraft"],
    },
    "quiet": {
        "headline": "Nothing is using the apps right now", "sub": "Each app starts when a chat needs it, and stops when none does.", "numbers": (0, 0, 0), "look": "Asleep",
        "assistants": [(CC, "not working now"), (CD, "not working now"), (CX, "not working now")], "apps": [],
        "ready": ["figcraft", "photocraft", "vectorcraft", "wordcraft"], "off": ["lightcraft"],
    },
    "looking": {"headline": "Looking for the ArtCraft apps on this computer\u2026", "sub": "", "look": "Around"},
    "none": {"headline": "No ArtCraft apps on this computer yet", "sub": "Install one with the ArtCraft launcher: it shows up here by itself, ready to set up.", "look": "Ahead",
             "buttons": [("Get the ArtCraft launcher", "Go"), ("Look again", "Sky"), ("Look in a folder\u2026", "Sky")]},
    "found": {"headline": "Found 8 apps on this computer", "sub": "Set them all up in one go, or add them one by one below.", "look": "Ahead", "buttons": [("Set up everything", "Go")],
              "found": ["figcraft", "gridcraft", "lightcraft", "pdfcraft", "photocraft", "stencilcraft", "vectorcraft", "wordcraft"]},
}
SCENES["news"] = {**SCENES["main"], "notice": True}
SCENES["working"] = {**SCENES["main"], "sub": "Turning on GridCraft\u2026  1 of 2", "busy": True}


# ---------------------------------------------------------------- the design system


def tokens(k):
    colours = k.do("variable.createCollection", {"name": "Colour", "modes": [LIGHT, DARK]}, "c_colour")
    names = k.do("variable.createCollection", {"name": "Names", "modes": ["Default"]}, "c_names")
    k.vars.update({"@Colour": colours, "@Names": names})
    for name, (light, dark, use) in COLOURS.items():
        k.vars[name] = k.do("variable.create", {"collection": colours, "name": f"colour/{name}", "type": "color", "values": {LIGHT: light, DARK: dark}, "description": use})
    for kind, known in (("app", APPS), ("assistant", ASSISTANTS)):
        for ident, (name, colour, *_) in known.items():
            k.vars[f"{kind}/{ident}"] = k.do("variable.create", {"collection": names, "name": f"{kind}/{ident}", "type": "color", "values": {"Default": colour}, "description": name})
    for step in landing.SPACE:
        k.vars[f"space/{step}"] = k.do("variable.create", {"collection": names, "name": f"space/{step}", "type": "number", "values": {"Default": step}, "description": "A step of the spacing scale"})
    for name, (size, line, tracking, use) in TYPE.items():
        specimen = k.node("text", None, name, extra={"text": name}, fontFamily=FONT, fontStyle="Light", fontSize=size, lineHeight=line, letterSpacing=tracking)
        k.do("style.create", {"type": "text", "name": name, "from": specimen, "description": use})
        k.do("edit.delete", {"ids": [specimen]})


def foundations(k):
    page = k.column(None, "Foundations", 1280, fill="window", padding=64, gap=48)
    k.text(page, "Craft MCP Hub, the control panel", "Headline", "strong")
    k.text(page, "The octopus of the landing page, at work: it sits at the water line, and every chat is one of its arms, from the assistant that opened it to the app it uses. "
                 "The colours are the panel\u2019s own, with the landing\u2019s night for the band in the dark. The type is egui\u2019s own Ubuntu Light, as today.", "Body", "text", w=760)
    for mode in (LIGHT, DARK):
        box = k.column(page, f"Colours, {mode.lower()}", 1152, fill="window", gap=16, padding=24, cornerRadius=16)
        k.mode(box, "Colour", mode)
        k.text(box, f"Colours, {mode.lower()}", "Name", "strong")
        grid = k.row(box, "Swatches", 1104, wrap=True, gap=16, crossGap=16)
        for name, (light, dark, use) in COLOURS.items():
            cell = k.column(grid, name, 131, gap=4)
            k.node("rectangle", cell, "Swatch", 131, 44, fill=name, stroke="line", strokeWeight=1, strokeAlign="inside", cornerRadius=6)
            k.text(cell, name, "Body", "strong")
            k.text(cell, f"{light if mode == LIGHT else dark}\n{use}", "Line", "muted", w=131)
    for title, kind, known in (("Apps", "app", APPS), ("Assistants", "assistant", ASSISTANTS)):
        box = k.column(page, title, 1152, gap=16)
        k.text(box, f"{title}, each in its own colour", "Name", "strong")
        grid = k.row(box, title, 1152, wrap=True, gap=16, crossGap=12)
        for ident, (name, *_) in known.items():
            cell = k.row(grid, name, 131, gap=8, crossAlign="center")
            k.node("ellipse", cell, "Colour", 12, 12, fill=f"{kind}/{ident}")
            k.text(cell, name, "Line", "text")
    box = k.column(page, "Type", 1152, gap=16)
    k.text(box, "Type", "Name", "strong")
    for name, (size, line, _, use) in TYPE.items():
        row = k.row(box, name, gap=32, crossAlign="center")
        k.text(row, f"{name}, {size:g}/{line}\n{use}", "Line", "muted", w=300)
        k.text(row, "READY \u00b7 EACH STARTS WHEN A CHAT NEEDS IT" if name == "Caption" else "3 assistants are working in 3 apps", name, "strong")


def bars(shape):
    """The last hour, two minutes to a bar, as one path 96 wide and 26 high."""
    r, out = random.Random(shape), []
    for i in range(30):
        t, noise = i / 29, 0.6 + r.random() * 0.8
        level = {"Busy": 0.12 + 0.62 * t ** 1.5, "Steady": 0.6, "Earlier": max(0.0, 0.85 * (1 - abs(t - 0.45) * 2.4)) if t < 0.8 else 0}[shape]
        h = max(1.0, min(26.0, 26 * level * noise))
        out.append(f"M{i * 3.2:.1f} {26 - h:.1f} h2.1 v{h:.1f} h-2.1 Z")
    return " ".join(out)


GRAPHS = ("Busy", "Steady", "Earlier")
CARDS = {"Working": ("surface", "jade-text"), "Idle": ("surface", "muted"), "Library": ("surface", "muted"), "Not added": ("amber-tile", "amber-text"), "Not working": ("red-tile", "red-text")}
WAITS = {"Ready": ("jade-text", "Turn off", "button", "text"), "Off": ("muted", "Turn on", "wash", "jade-text"), "Not added": ("amber-text", "Add", "wash", "jade-text")}
KINDS = {"Go": ("go", "on-go"), "Sky": ("sky-soft", "on-sky"), "Main": ("jade", "on-jade"), "Plain": ("button", "text"), "Turn on": ("wash", "jade-text")}
LOOKS = {"Ahead": (0, 0, 0), "At what needs you": (0.9, 0.75, 0), "Around": (-0.9, -0.3, 0), "Asleep": (0, 0.6, 1)}
HEADS = (150, 112, 96, 76)


def components(k, page):
    """The pieces used more than once, each with its states as variants."""
    c = {}
    board = k.column(page, "Components", 1280, fill="window", padding=64, gap=48)

    def shelf(title, ground="window"):
        k.text(board, title, "Name", "strong")
        return k.column(board, title, 1152, fill=ground, padding=24, gap=24, cornerRadius=16)

    def push(parent, kind, text, name="Button", height=30):
        fill, ink = KINDS[kind]
        node = k.node("component" if name == "Button" else "frame", parent, name, None, height, layout="horizontal", sizingH="hug", sizingV="fixed", padding=[0, 12, 0, 12], mainAlign="center",
                      crossAlign="center", fill=fill, cornerRadius=7)
        return node, k.text(node, text, "Body", ink, name="Label")

    box = shelf("Octopus: where it looks says what is going on", "sky")
    for width in HEADS:
        made = []
        for look, (dx, dy, shut) in LOOKS.items():
            s = width / 300
            piece = k.node("component", box, f"Look={look}", width, round(width * 230 / 300, 1))
            k.picture(piece, ROOT / "site/img/head.webp", width, width * 230 / 300, "Engraving")
            cx, cy, opened_ = 115 * s, 197.4 * s, 1 - shut

            def turned(x, y):
                a = -0.13
                return cx + (x * math.cos(a) - y * math.sin(a)) * s, cy + (x * math.sin(a) + y * math.cos(a)) * s
            k.node("vector", piece, "Eye", extra={"path": closed([turned(18.5 * math.cos(t / 40 * math.tau), 14 * math.sin(t / 40 * math.tau)) for t in range(40)])}, fill=IVORY)
            px, py, w, h = dx * 5, dy * 4 * opened_, 16.5, 4.3 * opened_ + 0.9
            pupil = [(px + sx * (w - h) + h * math.cos(t), py + h * math.sin(t)) for sx, lo in ((1, -90), (-1, 90)) for t in (math.radians(lo + d) for d in range(0, 181, 15))]
            k.node("vector", piece, "Pupil", extra={"path": closed([turned(*p) for p in pupil])}, fill=INK)
            made.append((f"Look={look}", piece, {}))
        shown = k.variants(f"Octopus {width}", made)
        k.do("node.set", {"ids": [shown], "layout": "horizontal"})
        c[f"octopus {width}"] = {look: k.made[f"Look={look}"] for look in LOOKS}

    box = shelf("Band: tab, menu, number", "sky")
    made = []
    for state, fill, ink in (("Open", "tab", "on-tab"), ("Closed", "none", "on-sky")):
        piece = k.node("component", box, f"State={state}", 92, 30, layout="horizontal", mainAlign="center", crossAlign="center", fill=fill, cornerRadius=8, sizingH="fixed", sizingV="fixed")
        made.append((f"State={state}", piece, {"Label": k.text(piece, "Overview", "Body", ink, name="Label")}))
    k.variants("Tab", made, [("Label", "Overview")])
    c["tab"] = k.made
    c["menu"] = k.node("component", box, "Menu", 32, 32, fill="sky-soft", cornerRadius=8)
    for i in range(3):
        k.node("ellipse", c["menu"], "Dot", 3.6, 3.6, x=9.2 + i * 5, y=14.2, fill="on-sky")
    made = []
    for state in ("Plain", "Needs you"):
        piece = k.node("component", box, f"State={state}", layout="vertical", gap=1, sizingH="hug", sizingV="hug")
        figure = k.text(piece, "3", "Figure", "on-sky", name="Figure")
        line = k.row(piece, "Line", gap=5, crossAlign="center")
        if state != "Plain":
            k.node("ellipse", line, "Dot", 8, 8, fill="sky-alert")
        made.append((f"State={state}", piece, {"Figure": figure, "Label": k.text(line, "apps working", "Line", "on-sky-soft", name="Label")}))
    k.variants("Number", made, [("Figure", "3"), ("Label", "apps working")])
    c["number"] = k.made

    box = shelf("Buttons: the band\u2019s two, and the cards\u2019 three")
    made = []
    for kind in KINDS:
        piece, label = push(box, kind, "Turn on")
        made.append((f"Kind={kind}", piece, {"Label": label}))
    k.variants("Button", made, [("Label", "Turn on")])
    c["button"] = k.made

    box = shelf("App in use")
    made = []
    for state, (fill, ink) in CARDS.items():
        for graph in GRAPHS if state in ("Working", "Idle") else ("None",):
            key = f"State={state}, Hour={graph}"
            piece = k.node("component", box, key, 433, 60, layout="horizontal", gap=12, padding=[0, 14, 0, 14], crossAlign="center", fill=fill, cornerRadius=12, sizingH="fixed", sizingV="fixed")
            k.node("rectangle", piece, "Bar", 4, 30, fill="app/photocraft", cornerRadius=2)
            said = k.column(piece, "Words", gap=1)
            k.set(said, sizingH="fill")
            texts = {"Name": k.text(said, "PhotoCraft", "Name", "strong", name="Name"), "Line": k.text(said, state, "Line", ink, name="Line")}
            if graph != "None":
                k.node("vector", piece, "Hour", extra={"path": bars(graph)}, fill="app/photocraft")
            else:
                texts["Action"] = push(piece, "Plain" if state == "Library" else "Main", "Restart", "Action")[1]
            made.append((key, piece, texts))
    made.sort(key=lambda one: "Action" not in one[2])  # the first one names the properties
    k.variants("App card", made, [("Name", "PhotoCraft"), ("Line", "Working"), ("Action", "Restart")])
    c["card"] = k.made

    box = shelf("Assistant")
    made = []
    for state, fill in (("Rest", "surface"), ("Pointed at", "lit")):
        piece = k.node("component", box, f"State={state}", 196, 62, layout="horizontal", gap=11, padding=[0, 12, 0, 14], crossAlign="center", fill=fill, cornerRadius=12, sizingH="fixed", sizingV="fixed")
        k.node("ellipse", piece, "Dot", 14, 14, fill="assistant/claude-code")
        said = k.column(piece, "Words", gap=1)
        made.append((f"State={state}", piece, {"Name": k.text(said, "Claude Code", "Name", "strong", name="Name"), "Line": k.text(said, "working in 2 apps", "Line", "muted", name="Line")}))
    k.variants("Assistant", made, [("Name", "Claude Code"), ("Line", "working in 2 apps")])
    c["assistant"] = k.made

    box = shelf("App not in use")
    made = []
    for state, (ink, action, fill, on) in WAITS.items():
        piece = k.node("component", box, f"State={state}", 306, 56, layout="horizontal", gap=12, padding=[0, 12, 0, 14], crossAlign="center", fill="surface", cornerRadius=12, sizingH="fixed", sizingV="fixed")
        k.node("rectangle", piece, "Bar", 4, 26, fill="app/photocraft", cornerRadius=2)
        said = k.column(piece, "Words", gap=1)
        k.set(said, sizingH="fill")
        name = k.text(said, "PhotoCraft", "Name", "strong", name="Name")
        line = k.row(said, "State", gap=5, crossAlign="center")
        if state == "Not added":
            k.node("ellipse", line, "Dot", 8, 8, fill="amber")
        else:
            k.node("ellipse", line, "Ring", 8, 8, fill="none", stroke=ink, strokeWeight=1.5, strokeAlign="inside")
        k.text(line, state, "Line", ink)
        push_ = k.row(piece, "Action", None, 28, padding=[0, 12, 0, 12], crossAlign="center", fill=fill, cornerRadius=7)
        k.text(push_, action, "Body", on, name="Label")
        made.append((f"State={state}", piece, {"Name": name}))
    k.variants("Waiting card", made, [("Name", "PhotoCraft")])
    c["waiting"] = k.made

    box = shelf("Details of an app: as today")
    made = []
    for state in ("On", "Off"):
        piece = k.node("component", box, f"State={state}", 942, 140 if state == "On" else 74, fill="surface", cornerRadius=12)
        k.node("rectangle", piece, "Bar", 4, 30, x=16, y=10, fill="app/figcraft", cornerRadius=2)
        texts = {"Name": k.text(piece, "FigCraft", "Name", "strong", name="Name", x=34, y=13), "What": None}
        texts["What"] = k.text(piece, "Interface design and prototyping", "Line", "muted", name="What", x=128, y=16)
        texts["Files"] = k.text(piece, "C:\\Users\\Public\\Desktop\\Designs", "Body", "text", name="Files", x=34, y=43)
        if state == "On":
            change = k.row(piece, "Change", None, 20, x=326, y=42, padding=[0, 7, 0, 7], crossAlign="center", fill="button", cornerRadius=6)
            k.text(change, "Change\u2026", "Line", "text")
        k.text(piece, "\u00b7  port", "Line", "caption", x=400, y=44)
        port = k.row(piece, "Port", 62, 26, x=444, y=39, padding=[0, 9, 0, 9], crossAlign="center", fill="field", stroke="line", strokeWeight=1, strokeAlign="inside", cornerRadius=6)
        texts["Port"] = k.text(port, "7805", "Body", "strong", name="Port")
        if state == "On":
            texts["Server"] = k.text(piece, "\u00b7  server on for 2 h 24 min, 6 MB", "Line", "muted", name="Server", x=516, y=44)
        side = k.row(piece, "State", 120, 32, x=768, y=22, mainAlign="max", crossAlign="center")
        texts["Now"] = k.text(side, state, "Body", "jade-text" if state == "On" else "muted", name="Now")
        dots = k.frame(piece, "Menu", 30, 30, x=898, y=22, fill="button", cornerRadius=7)
        for i in range(3):
            k.node("ellipse", dots, "Dot", 3.4, 3.4, x=8.3 + i * 5, y=13.3, fill="strong")
        if state == "On":
            for x, head, value in ((26, "RUNS AS", "Shared"), (238, "USED BY", ""), (598, "RUNNING FOR", "1 h 4 min"), (728, "MEMORY", "254 MB"), (838, "PROCESS", "8755")):
                k.text(piece, head, "Caption", "caption", x=x, y=80)
                if value:
                    k.text(piece, value, "Body", "text", x=x, y=106)
            k.node("ellipse", piece, "Assistant", 9, 9, x=238, y=110.5, fill="assistant/claude-code")
            texts["User"] = k.text(piece, "Claude Code", "Body", "text", name="User", x=253, y=106)
        made.append((f"State={state}", piece, texts))
    k.variants("Details", made, [("Name", "FigCraft"), ("What", "Interface design and prototyping"), ("Files", "C:\\Users\\Public\\Desktop\\Designs"), ("Port", "7805"), ("Now", "On"), ("User", "Claude Code")])
    c["details"] = k.made
    return c


# ---------------------------------------------------------------- the window


class Panel:
    """The window at a size, in a theme, with one of the versions of its map:
    "water": the octopus at the water line, its arms down to the assistants and the apps;
    "sea": the same, with the map in the landing's dark sea in both themes;
    "porthole": the octopus in the middle of the map, where the hub's icon is today."""

    def __init__(self, k, c, parent, name, x, y, scene="main", dark=False, size=(1000, 804), version="water", tab="Overview", focus=None):
        self.k, self.c, self.scene, self.dark, self.version, self.tab, self.focus = k, c, SCENES[scene], dark, version, tab, focus
        self.w, self.h = size
        inner = self.w - 58 if self.w >= 560 else self.w - 42
        self.room = "Wide" if inner >= 1150 else "Normal" if inner >= 850 else "Narrow" if inner >= 560 else "Small"
        self.side = 16 if self.room == "Small" else 24
        self.inner = self.w - self.side * 2 - 10
        self.right = self.side + self.inner
        self.stacked, self.low = self.w < 760, self.h < 560
        self.starting = "apps" not in self.scene
        self.root = k.frame(parent, name, self.w, self.h, x=x, y=y, fill="window", clip=True, cornerRadius=10)
        k.mode(self.root, "Colour", DARK if dark else LIGHT)
        self.moving, self.still = [], []  # the arms, and the layers that stand for them, for the moving sketch
        self.measure()
        self.body()
        self.band()

    def measure(self):
        """Where the band ends, and where the octopus is."""
        self.lines = {"Wide": 236, "Normal": 196}.get(self.room, 156)
        self.cards = min(620, self.inner * 0.45) if self.room == "Wide" else min(470, self.inner * 0.46) if self.room == "Normal" else max(300, self.inner * 0.47)
        self.cards = round(self.cards)
        self.apps_at = self.right - self.cards
        gap = self.side + self.lines
        self.hub = (gap + self.apps_at) / 2
        self.trunk = min(47, (self.apps_at - gap) * 0.24)  # how wide the arms are together at their roots, on each side
        self.head = None
        if self.starting:
            self.level = 190
            if self.room != "Small":
                self.hub, self.head = self.w - 170, 150
        elif self.h < 420:  # no height to spare: the arms come out of the water alone
            self.level = 128
        elif self.stacked:
            self.level = 212 if self.room != "Small" else 200
            self.head = 96
            if self.room == "Small":
                self.hub = self.w - 92
        elif self.version == "porthole" or self.tab == "Details":
            self.level = 148
        elif self.low:
            self.level, self.head = 180, 76
        else:
            self.level, self.head = 208, 112
        if self.version == "porthole":
            self.head = None

    # ------------------------------------------------ the band

    def band(self):
        k, w, level = self.k, self.w, self.level
        under = not self.starting and self.tab == "Overview" and self.version != "porthole" and self.room != "Small"  # the arms go under here
        calm = self.hub if self.head or under else None
        edge = [(x, water(x, level, calm)) for x in range(0, w + 1, 6)] + [(w, water(w, level, calm))]
        k.node("vector", self.root, "Sky", extra={"path": closed([(0, 0), (w, 0), *edge[::-1]])}, fill="sky")
        if self.head:
            hw = self.head
            hh, r = hw * 230 / 300, hw * 0.53
            mx, my = self.hub + hw * 0.2, level - hh * 0.3
            disc = [(mx + r * math.cos(a / 90 * math.tau), my + r * math.sin(a / 90 * math.tau)) for a in range(90)]
            k.node("vector", self.root, "Moon", extra={"path": closed([(x, min(y, water(x, level, calm))) for x, y in disc])}, fill="moon")
            shown = "Asleep" if self.scene["look"] == "Asleep" else self.scene["look"]
            k.copy(self.c[f"octopus {hw}"][shown], self.root, "Octopus", x=round(self.hub - hw * 0.29, 1), y=round(level - hh + 1.5, 1))
            self.eye = (self.hub - hw * 0.29 + 115 * hw / 300, level - hh + 1.5 + 197.4 * hw / 300, hw / 300)
        r, foam = random.Random(5), []
        for row in range(2):
            x = -14 + row * 30
            while x < w:
                long = 16 + r.random() * 22
                if calm is None or abs(x + long / 2 - self.hub) > 84 or self.starting:
                    y = water(x, level, calm) + 9 + row * 8
                    foam.append(f"M{x:.1f} {y:.1f} q{long / 2:.1f} 2.6 {long:.1f} 0")
                x += long + 40 + r.random() * 60
        foam = k.node("vector", self.root, "Foam", extra={"path": " ".join(foam)}, fill="none", stroke="foam", strokeWeight=1.6, strokeCap="round")
        if self.version == "sea":
            k.mode(foam, "Colour", DARK)
        if under and self.scene["apps"]:
            rings = " ".join(f"M{self.hub - a:.1f} {level + y:.1f} Q{self.hub:.1f} {level + y + d:.1f} {self.hub + a:.1f} {level + y:.1f}" for a, y, d in ((self.trunk + 12, 1.5, 9), (self.trunk + 26, 4, 15)))
            self.still.append(k.node("vector", self.root, "Rings", extra={"path": rings}, fill="none", stroke="window" if self.version != "sea" else INK, strokeWeight=1.8, strokeCap="round"))
            self.rings = rings
        side = self.side
        k.picture(self.root, ROOT / "assets/icons/linux/hicolor/64x64/apps/craft-mcp-hub.png", 30, 30, "Icon", x=0, y=0)
        k.do("node.set", {"ids": [R(k.steps[-1]["as"], "id")], "x": side, "y": 17})
        k.text(self.root, "Craft MCP Hub", "Body", "on-sky", x=side + 40, y=23)
        if not self.starting or self.scene.get("found"):
            tabs = k.row(self.root, "Tabs", x=side + 150, y=15, padding=2, fill="sky-soft", cornerRadius=10)
            for label in ("Overview", "Details"):
                k.copy(self.c["tab"][f"State={'Open' if label == self.tab else 'Closed'}"], tabs, label, props={"Label": label})
        k.copy(self.c["menu"], self.root, "Menu", x=w - side - 32, y=16)
        small = self.room == "Small"
        said = k.column(self.root, "Words", x=side, y=66 if not self.starting else 72, gap=3)
        k.text(said, self.scene["headline"], "Headline small" if small else "Headline", "on-sky", name="Headline")
        line = k.row(said, "Second line", gap=8, crossAlign="center")
        if self.scene.get("busy"):
            k.node("vector", line, "Turning", extra={"path": opened([(7 + 5.5 * math.cos(a / 24 * math.tau), 7 + 5.5 * math.sin(a / 24 * math.tau)) for a in range(0, 18)])}, fill="none", stroke="on-sky", strokeWeight=1.8, strokeCap="round")
        if self.scene["sub"]:
            k.text(line, self.scene["sub"], "Body", "on-sky-soft", name="Sub", **({"w": w - side * 2} if small else {}))
        if self.starting:
            if self.scene.get("buttons"):
                acts = k.row(self.root, "Actions", x=side, y=136, gap=8)
                for label, kind in self.scene["buttons"]:
                    k.copy(self.c["button"][f"Kind={kind}"], acts, label, props={"Label": label})
            return
        if self.low:
            return
        working, chats, needs = self.scene["numbers"]
        if small:
            place = k.row(self.root, "Numbers", x=self.side, y=self.level - 60, gap=20, crossAlign="center")
        else:
            place = k.row(self.root, "Numbers", 300, x=w - side - 300, y=self.level - 66 if self.stacked else 70, gap=20, mainAlign="max", crossAlign="center")
        for figure, label, state in ((working, "app working" if working == 1 else "apps working", "Plain"), (chats, "chats", "Plain"), (needs, "need you" if needs != 1 else "needs you", "Needs you")):
            if state == "Plain" or figure:
                if label != "apps working" and label != "app working":
                    k.node("rectangle", place, "Rule", 1, 42, fill="on-sky-soft", opacity=0.3)
                k.copy(self.c["number"][f"State={state}"], place, label, props={"Figure": str(figure), "Label": label})

    # ------------------------------------------------ under it

    def body(self):
        k = self.k
        y = self.level + 26
        if self.starting:
            y = self.first(y)
        elif self.tab == "Details":
            y = self.details(y - 4)
        else:
            y = self.listed(y) if self.room == "Small" else self.map(y)
        for heading, state, idents in (("READY \u00b7 EACH STARTS WHEN A CHAT NEEDS IT", "Ready", self.scene.get("ready")), ("OFF \u00b7 TURN ONE ON TO USE IT", "Off", self.scene.get("off"))):
            if idents and self.tab == "Overview" and y < self.h:
                y = self.waiting(y, heading, state, idents)
        foot = self.notice() if self.scene.get("notice") else 0
        if y > self.h - foot:
            top = self.level + 20
            tall = self.h - foot - top - 10
            k.node("rectangle", self.root, "Scroll track", 6, tall, x=self.w - self.side - 6, y=top, fill="surface", cornerRadius=3)
            k.node("rectangle", self.root, "Scroll bar", 6, round(tall * tall / (y - top)), x=self.w - self.side - 6, y=top, fill="button", cornerRadius=3)

    def notice(self):
        """A new version: at the foot of the window, where the arms don't pass. A note floats over it, as today."""
        k, y = self.k, self.h - 62
        k.node("rectangle", self.root, "Foot", self.w, 62, x=0, y=y, fill="window")
        bar = k.row(self.root, "New version", self.w - 2 * self.side, 42, x=self.side, y=y + 6, gap=12, padding=[0, 14, 0, 16], crossAlign="center", fill="wash", cornerRadius=12)
        k.node("ellipse", bar, "Dot", 8, 8, fill="jade")
        said = k.row(bar, "Words", gap=12, crossAlign="center")
        k.set(said, sizingH="fill")
        k.text(said, "Craft MCP Hub 0.7.0 is available", "Body", "strong")
        k.text(said, "you have 0.6.0", "Line", "muted")
        for link, ink in (("See what\u2019s new", "jade-text"), ("Copy the update command", "jade-text"), ("Later", "muted")):
            k.text(bar, link, "Line", ink)
        holder = k.row(self.root, "Note\u2019s place", self.w, 42, x=0, y=y - 52, mainAlign="center")
        note = k.row(holder, "Note", None, 42, gap=10, padding=[0, 18, 0, 16], crossAlign="center", fill=INK, cornerRadius=21)
        k.node("vector", note, "Done", extra={"path": "M0 5 L4 9 L11 0"}, fill="none", stroke=JADE, strokeWeight=1.8, strokeCap="round")
        k.text(note, "2 new apps are on.", "Body", IVORY)
        k.text(note, "Start a new chat to use them.", "Body", "#A39E92")
        return 62

    def caption(self, text, x, y, parent=None):
        self.k.text(parent or self.root, text, "Caption", "caption", x=x, y=y)

    def painted(self, node, layer, colour):
        found = R(self.k.do("node.find", {"root": node, "name": layer, "limit": 1})["$ref"], "ids/0")
        self.k.set(found, fill=colour)

    def waiting(self, y, heading, state, idents):
        k, columns = self.k, 1 if self.room == "Small" else 3
        self.caption(heading, self.side, y)
        width = (self.inner - (columns - 1) * 12) // columns
        for i, ident in enumerate(idents):
            node = k.copy(self.c["waiting"][f"State={state}"], self.root, APPS[ident][0], props={"Name": APPS[ident][0]}, width=width,
                          x=self.side + i % columns * (width + 12), y=y + 20 + i // columns * 66)
            self.painted(node, "Bar", f"app/{ident}")
        return y + 20 + (len(idents) + columns - 1) // columns * 66 + 16

    def first(self, y):
        k = self.k
        if self.scene.get("found"):
            self.caption("YOUR AI ASSISTANTS", self.side, y)
            row = k.row(self.root, "Assistants", x=self.side, y=y + 22, gap=18)
            for ident in (CC, CD, VS, CX):
                one = k.row(row, ASSISTANTS[ident][0], gap=7, crossAlign="center")
                k.node("ellipse", one, "Dot", 10, 10, fill=f"assistant/{ident}")
                k.text(one, ASSISTANTS[ident][0], "Body", "text")
            return self.waiting(y + 62, "FOUND ON THIS COMPUTER", "Not added", self.scene["found"])
        if not self.scene["sub"]:  # looking for the apps
            x, y = self.w / 2, (self.level + self.h) / 2
            k.node("vector", self.root, "Turning", extra={"path": opened([(x + 17 * math.cos(a / 24 * math.tau), y - 24 + 17 * math.sin(a / 24 * math.tau)) for a in range(19)])}, fill="none", stroke="jade", strokeWeight=2.4, strokeCap="round")
            k.text(self.root, "This takes a moment.", "Body", "muted", x=x - 62, y=y + 12)
        if self.scene.get("buttons"):
            k.text(self.root, "Using a fork or your own build? Add it with \u00b7\u00b7\u00b7 \u203a Add a custom app.", "Body", "muted", x=self.side, y=y)
            k.text(self.root, f"Not installed ({len(APPS)})", "Body", "text", x=self.side + 16, y=y + 40)
            k.node("vector", self.root, "Fold", x=self.side, y=y + 45, extra={"path": "M0 0 L6 4 L0 8 Z"}, fill="text")
            k.text(self.root, "They show up here as soon as you install them.", "Line", "muted", x=self.side + 134, y=y + 41)
        return y + 80

    def card(self, one, x, y, width, parent):
        k, action = self.k, one["action"]
        props = {"Name": one["name"], "Line": one["line"], **({"Action": action} if action else {})}
        node = k.copy(self.c["card"][f"State={one['state']}, Hour={'None' if action else one['graph']}"], parent, one["name"], props=props, width=width, x=x, y=y)
        self.painted(node, "Bar", f"app/{one['id']}")
        if not action:
            self.painted(node, "Hour", f"app/{one['id']}")
        return node

    def listed(self, y):
        """A small window has no room for the arms: a dot per chat, as today."""
        k = self.k
        self.caption("APPS IN USE", self.side, y)
        row = k.row(self.root, "Assistants", x=self.side, y=y + 20, gap=14, crossAlign="center")
        for ident, _ in self.scene["assistants"]:
            one = k.row(row, ASSISTANTS[ident][0], gap=6, crossAlign="center")
            k.node("ellipse", one, "Dot", 9, 9, fill=f"assistant/{ident}")
            k.text(one, ASSISTANTS[ident][0], "Body", "text")
        k.text(row, "+ Add an assistant", "Line", "jade-text")
        y += 50
        said = {"Working": 48, "Idle": 22, "Not added to Codex yet": 131, "Not working": 68}
        for one in self.scene["apps"]:
            self.card(one, self.side, y, self.inner, self.root)
            for i, (who, _) in enumerate(one["chats"]):
                k.node("ellipse", self.root, "Chat", 9, 9, x=self.side + 30 + said[one["line"]] + 8 + i * 12, y=y + 35, fill=f"assistant/{who}")
            y += 74
        return y + 8

    def details(self, y):
        k = self.k
        field = k.row(self.root, "Search", 300, 30, x=self.side, y=y, padding=[0, 12, 0, 12], crossAlign="center", fill="field", stroke="line", strokeWeight=1, strokeAlign="inside", cornerRadius=6)
        k.text(field, "Search apps", "Body", "caption")
        for x, label in ((342, "State"), (416, "Assistants")):
            pill = k.row(self.root, label, None, 30, x=x, y=y, gap=6, padding=[0, 11, 0, 11], crossAlign="center", fill="surface", cornerRadius=15)
            k.text(pill, label, "Body", "text")
            k.node("vector", pill, "Fold", extra={"path": "M0 0 L8 0 L4 5 Z"}, fill="muted")
        y += 48
        for ident, state, files, port, user in (("figcraft", "On", "C:\\Users\\Public\\Desktop\\Designs", "7805", "Claude Code"), ("photocraft", "On", "C:\\Users\\Public\\Pictures", "7801", "Claude Code"),
                                                ("gridcraft", "Off", "\u2014", "7808", None), ("lightcraft", "Off", "Library: none open", "7803", None), ("wordcraft", "On", "C:\\Users\\Public\\Documents", "7806", "Claude Code")):
            name, _, what = APPS[ident]
            props = {"Name": name, "What": what, "Files": files, "Port": port, "Now": state, **({"User": user} if user else {})}
            node = k.copy(self.c["details"][f"State={state}"], self.root, name, props=props, x=self.side, y=y, width=self.inner)
            self.painted(node, "Bar", f"app/{ident}")
            y += (140 if state == "On" else 74) + 14
        return y

    # ------------------------------------------------ the map

    def map(self, y):
        k, scene, side = self.k, self.scene, self.side
        ground = self.root
        assistants, apps = scene["assistants"], scene["apps"]
        gap = 10 if len(assistants) > 4 else 18
        cards_top = y + 22
        tall = max(len(apps) * 68 - 8, len(assistants) * (62 + gap) - gap + 40, 262)
        if self.version == "sea":
            ground = k.frame(self.root, "Sea", self.w, cards_top + tall + 28, fill=INK, clip=True)
            k.mode(ground, "Colour", DARK)
        self.caption("ASSISTANTS", side, y, ground)
        self.caption("APPS IN USE", self.apps_at, y, ground)
        first = cards_top
        if self.version == "porthole":
            first += (tall - (len(assistants) * (62 + gap) - gap + 40)) / 2
        lines = {ident: first + i * (62 + gap) for i, (ident, _) in enumerate(assistants)}
        near = {one for one in self.focus and [self.focus] or []}
        dim = lambda who: bool(near) and who not in near  # noqa: E731
        for ident, line in assistants:
            node = k.copy(self.c["assistant"][f"State={'Pointed at' if ident in near else 'Rest'}"], ground, ASSISTANTS[ident][0], props={"Name": ASSISTANTS[ident][0], "Line": line}, width=self.lines, x=side,
                          y=round(lines[ident]), **({"opacity": 0.4} if dim(ident) else {}))
            self.painted(node, "Dot", f"assistant/{ident}")
            if self.room == "Narrow":
                k.set(R(k.do("node.find", {"root": node, "name": "Name", "type": "text", "limit": 1})["$ref"], "ids/0"), fontSize=14)
        k.text(ground, "+ Add an assistant", "Line", "jade-text", x=side + 6, y=round(first + len(assistants) * (62 + gap) - gap + 9))
        if not apps:
            empty = k.row(ground, "Nothing in use", self.cards, tall - 40, x=self.apps_at, y=cards_top, mainAlign="center", crossAlign="center", fill="surface", cornerRadius=12)
            k.text(empty, "No chat is working in an app right now.", "Body", "muted")
        for i, one in enumerate(apps):
            node = self.card(one, self.apps_at, cards_top + i * 68, self.cards, ground)
            if near and not any(who in near for who, _ in one["chats"]):
                k.set(node, opacity=0.4)
        self.still.append(k.frame(ground, "Arms", self.w, self.h, clip=False))
        self.arms(self.still[0], lines, cards_top, tall, dim)
        self.places = {ident: (side, round(y), self.lines, 62) for ident, y in lines.items()}
        if self.version == "porthole":
            self.porthole(ground, cards_top + tall / 2 - 14)
        return cards_top + tall + (28 if self.version != "sea" else 54)

    def arms(self, parent, lines, cards_top, tall, dim):
        """One arm per chat, twice: from the octopus to the assistant that opened it, and to the app it
        uses. The nearer an end is to the top, the further out its root: no arm crosses another."""
        k, apps = self.k, self.scene["apps"]
        order = list(lines)
        chats = [(who, i, state) for i, one in enumerate(apps) for who, state in one["chats"]]
        if not chats:
            return
        thick = {WORKING: (11, 1.5), IDLE: (5, 1.2), FAILED: (2, 2)}
        reach = self.apps_at - self.side - self.lines
        trunk = self.trunk
        drawn = []
        for way in (-1, 1):
            mine = sorted(chats, key=lambda c: (order.index(c[0]), c[1])) if way < 0 else chats
            wide = sum(thick[state][0] + 1.5 for *_, state in mine)
            fit = min(1.0, trunk / wide)
            at = 0.0
            for one in mine:
                who, i, state = one
                root, tip = thick[state]
                mid = at + (root + 1.5) * fit / 2
                at += (root + 1.5) * fit
                if way < 0:
                    group = [c for c in mine if c[0] == who]
                    room = min(13, 46 / max(1, len(group) - 1))
                    end = (self.side + self.lines + 1, lines[who] + 31 + (group.index(one) - (len(group) - 1) / 2) * room)
                else:
                    group = [c for c in mine if c[1] == i]
                    room = min(16, 44 / max(1, len(group) - 1))
                    end = (self.apps_at - 1, cards_top + i * 68 + 30 + (group.index(one) - (len(group) - 1) / 2) * room)
                handle = min(74, reach * 0.26)
                if self.version == "porthole":
                    turn = math.radians(-14 + 66 * mid / max(at, wide * fit))
                    cy = cards_top + tall / 2 - 14
                    start = (self.hub + way * 56 * math.cos(turn), cy + 56 * math.sin(turn))
                    lead = (start[0] + way * math.cos(turn) * reach * 0.2, start[1] + math.sin(turn) * reach * 0.2)
                else:
                    start = (self.hub + way * (trunk + 3 - mid), self.level - 10)
                    lead = (start[0] - way * 2, start[1] + max(34, (end[1] - start[1]) * 0.72))
                late = (end[0] - way * handle, end[1] + 3)
                points = bent(start, lead, late, end)
                thin = 0.55 + 0.45 * fit if fit < 1 else 1
                if state != FAILED:
                    points += curled(end, 0 if way > 0 else math.pi, min(6.6 if state == WORKING else 4, room * 0.45), -way)
                self.moving.append({"who": who, "app": i, "state": state, "way": way, "colour": ASSISTANTS[who][1], "through": [start, lead, late, end], "room": room, "thin": thin})
                drawn.append((state, who, i, way, points, root * thin, tip))
        for state, who, i, way, points, root, tip in sorted(drawn, key=lambda d: (not dim(d[1]), d[0])):
            name = f"{ASSISTANTS[who][0]}\u2019s chat in {apps[i]['name']}, {'to it' if way > 0 else 'from it'}"
            see = (0.12 if dim(who) else 1) * {WORKING: 1, IDLE: 0.5, FAILED: 0.85}[state]
            if state == FAILED:
                k.node("vector", parent, name, extra={"path": opened(points)}, fill="none", stroke=f"assistant/{who}", strokeWeight=1.8, dashes=[5, 5], opacity=see)
                continue
            arm = Arm(points, root, tip)
            k.node("vector", parent, name, extra={"path": closed(arm.outline())}, fill=f"assistant/{who}", opacity=see)
            if state == WORKING:
                spots = arm.suckers(way)
                if spots:
                    k.node("vector", parent, "Suckers", extra={"path": discs(spots)}, fill="window" if self.version != "sea" else INK, opacity=see)

    def porthole(self, parent, cy):
        k, r, hw = self.k, 64, 112
        hh, level = hw * 230 / 300, cy + 30
        ring = [(self.hub + r * math.cos(a / 120 * math.tau), cy + r * math.sin(a / 120 * math.tau)) for a in range(120)]
        k.node("ellipse", parent, "Sky", 2 * r, 2 * r, x=self.hub - r, y=cy - r, fill=JADE)
        k.copy(self.c["octopus 112"][self.scene["look"]], parent, "Octopus", x=round(self.hub - hw * 0.47, 1), y=round(level - hh + 1.5, 1))
        k.node("vector", parent, "Sea", extra={"path": closed([(x, max(y, water(x * 1.6, level) if abs(x - self.hub) > 40 else level + 1)) for x, y in ring])}, fill=INK)


# ---------------------------------------------------------------- the file


def contrast(a, b):
    def light(colour):
        return sum(w * (v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4) for w, v in zip((0.2126, 0.7152, 0.0722), (int(colour[i:i + 2], 16) / 255 for i in (1, 3, 5))))
    hi, lo = sorted((light(a), light(b)), reverse=True)
    return (hi + 0.05) / (lo + 0.05)


def motion(k, screens):
    """panel-motion.html: the first version, moving. The window without its arms is a picture; the page draws them as the panel would."""
    work, pictures = landing.WORK, []
    k.do("node.set", {"ids": [node for screen in screens for node in screen.still], "visible": False})
    k.run()
    for screen in screens:
        out = work / f"still-{'dark' if screen.dark else 'light'}.webp"
        subprocess.run([landing.CLI, "export", "-o", str(out), "--page", "Versions", "--node", f"1 At the water line, {'dark' if screen.dark else 'light'}", "--scale", "2", str(k.file)], capture_output=True, timeout=60, check=True)
        pictures.append("data:image/webp;base64," + base64.b64encode(out.read_bytes()).decode())
    one = screens[0]
    facts = {"arms": one.moving, "eye": one.eye, "rings": one.rings, "level": one.level, "places": one.places, "size": [one.w, one.h], "grounds": COLOURS["window"][:2], "pictures": pictures}
    page = (HERE / "panel-motion.template").read_text(encoding="utf-8").replace("/*FACTS*/null", json.dumps(facts))
    (HERE / "panel-motion.html").write_text(page, encoding="utf-8", newline="\n")
    print("wrote", HERE / "panel-motion.html", len(page) // 1024, "KB")


def picture(file, page):
    out = HERE / f"panel-{page.lower()}.webp"
    subprocess.run([landing.CLI, "render", "-o", str(out), "--page", page, str(file)], capture_output=True, timeout=60, check=True)
    return out.name


def main():
    landing.WORK.mkdir(parents=True, exist_ok=True)
    poor = [(word, ground, mode, round(contrast(COLOURS[word][i], COLOURS[ground][i]), 2)) for i, mode in enumerate((LIGHT, DARK)) for word, ground in READS if contrast(COLOURS[word][i], COLOURS[ground][i]) < 4.5]
    print("text under 4.5 to 1:", poor or "none")
    k = Sketch()
    k.do("file.rename", {"name": "Craft MCP Hub panel"})
    k.do("page.rename", {"id": 1, "name": "Foundations"})
    pages = {name: k.do("page.add", {"name": name}, f"page_{name}") for name in ("Components", "Versions", "Screens", "States")}
    k.do("page.select", {"id": 1})
    tokens(k)
    foundations(k)
    k.run()
    k.do("page.select", {"id": pages["Components"]})
    c = components(k, pages["Components"])
    k.run()

    def show(page, name, x, y, **what):
        k.text(pages[page], name, "Name", INK, name=f"Title: {name}", x=x, y=y - 30)
        return Panel(k, c, pages[page], name, x, y, **what)
    moves = []
    k.do("page.select", {"id": pages["Versions"]})
    k.node("rectangle", pages["Versions"], "Ground", 3160, 1748, x=-40, y=-60, fill="#FFFFFF")
    for i, (name, version) in enumerate((("1 At the water line", "water"), ("2 At the water line, dark sea", "sea"), ("3 In the middle", "porthole"))):
        both = [show("Versions", f"{name}, {mode}", i * 1040, j * 844, version=version, dark=bool(j)) for j, mode in enumerate(("light", "dark"))]
        moves += both if version == "water" else []
    k.run()
    k.do("page.select", {"id": pages["Screens"]})
    for i, dark in enumerate((False, True)):
        mode, y = "dark" if dark else "light", i * 860
        show("Screens", f"Overview, {mode}", 0, y, dark=dark)
        show("Screens", f"Details, {mode}", 1040, y, dark=dark, tab="Details")
        show("Screens", f"Narrow, {mode}", 2080, y, dark=dark, size=(700, 804))
        show("Screens", f"Small, {mode}", 2820, y, dark=dark, size=(480, 804))
    show("Screens", "Wide, light", 0, 1720, size=(1320, 804))
    show("Screens", "Low, dark", 1360, 1720, size=(1000, 480), dark=True)
    show("Screens", "Lowest, light", 1360, 2240, size=(1000, 380))
    show("Screens", "Smallest, light", 2400, 1720, size=(480, 320))
    k.run()
    k.do("page.select", {"id": pages["States"]})
    for i, (name, what) in enumerate((("Nothing in use: asleep", {"scene": "quiet"}), ("Every app in use", {"scene": "many"}), ("Claude Code pointed at", {"focus": CC}), ("The hub at work", {"scene": "working"}),
                                      ("Looking for the apps", {"scene": "looking"}), ("No apps yet", {"scene": "none"}), ("Apps found", {"scene": "found"}), ("A new version, and a note", {"scene": "news"}),
                                      ("Nothing in use, dark", {"scene": "quiet", "dark": True}), ("Every app in use, dark", {"scene": "many", "dark": True}), ("Every app in use, dark sea", {"scene": "many", "version": "sea"}),
                                      ("Apps found, dark", {"scene": "found", "dark": True}))):
        show("States", name, i % 4 * 1040, i // 4 * 860, **what)
    k.do("page.select", {"id": 1})
    k.run()
    (HERE / "panel.figcraft").write_bytes(k.file.read_bytes())
    print("wrote", HERE / "panel.figcraft", k.file.stat().st_size // 1024, "KB")
    file = k.file
    motion(k, moves)
    with ThreadPoolExecutor(3) as pool:
        print(*pool.map(lambda page: picture(file, page), ("Versions", "Screens", "States")))


if __name__ == "__main__":
    sys.exit(main())
