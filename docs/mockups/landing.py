"""Makes the mockup of the landing page, landing.figcraft, from nothing.

    python docs/mockups/landing.py <work folder> [sheets]

It writes one script of FigCraft commands per phase into the work folder, runs them with figcraft-cli,
without a window, and leaves landing.figcraft next to this file. The words are in words.py. The work
folder must hold, first:
- panel/: pictures of the panel in each language, light-en.png, dark-en.png, light-it.png and so on, 1000 × 804,
  and light-narrow-en.png and so on, 480 × 900. The panel takes them itself, of its "readme" scene, when
  CRAFTHUB_PANEL_DEMO and CRAFTHUB_PANEL_SCREENSHOT are set.
- scenes/: the octopus and its arms, from the moving sketch (scenes.py). The sketch shows the sheets
  the arms bring up, which are components of this file: `sheets` makes only those, as pictures in sheets/.
Pages: Foundations (colours, type, spacing), Components, Screens (wide and phone, night and light, in
each language, and the social cards) and States.
"""

import json
import math
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import words

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = r"C:\Program Files\FigCraft\figcraft-cli.exe"
WORK = Path(sys.argv[1]).resolve()

INK, IVORY, JADE = "#0B0B0C", "#EFE9DC", "#1BA572"

# name: (light, night, what it is for). The panel's own colours (src/bin/crafthub-panel/theme.rs), and the sea's.
COLOURS = {
    "sky": (JADE, "#0C3325", "Behind the octopus"),
    "on-sky": (INK, IVORY, "Text on the sky"),
    "on-sky-soft": ("#0A3022", "#A9C2B2", "Second text on the sky"),
    "go": (INK, JADE, "The main button"),
    "go-hover": ("#2A2926", "#23B982", "The main button under the pointer"),
    "on-go": (IVORY, INK, "Text on the main button"),
    "sea": (INK, INK, "The sea: the conversation, the apps and the footer"),
    "on-sea": (IVORY, IVORY, "Text on the sea"),
    "on-sea-soft": ("#BDB7A9", "#BDB7A9", "Second text on the sea"),
    "on-sea-note": ("#A39E92", "#A39E92", "Notes on the sea"),
    "bubble": ("#1C1B19", "#1C1B19", "What you ask, and the choices at rest"),
    "bubble-hover": ("#2A2926", "#2A2926", "A choice under the pointer"),
    "answer": ("#12291F", "#12291F", "What your assistant answers"),
    "paper": (IVORY, "#121211", "The page below the sea"),
    "field": ("#F7F4EC", "#0B0B0C", "What is written into: the install line"),
    "line": ("#D3CBB9", "#2C2B28", "Rules between rows"),
    "strong": (INK, IVORY, "Titles and names"),
    "text": ("#24221E", "#CFC9BC", "Text"),
    "muted": ("#57534A", "#A39E92", "Second lines and notes"),
    "jade": (JADE, JADE, "The install band"),
    "jade-deep": ("#179463", "#179463", "A choice on jade, at rest"),
    "on-jade": (INK, INK, "Text on jade"),
    "on-jade-soft": ("#0A3022", "#0A3022", "Second text on jade"),
    "jade-text": ("#0E6E4B", "#3CC48F", "Marks on the page"),
    "wash": ("#CFE6D9", "#12291F", "What was just done: the line, copied"),
    "sheet": (IVORY, IVORY, "The sheet the arm holds: paper in both themes"),
    "sheet-line": ("#D3CBB9", "#D3CBB9", "What is drawn on the sheet"),
    "focus": (INK, IVORY, "The ring around what has the keyboard, on the page"),
}

# name: (wide, phone) as (size, line height, tracking), style, use
TYPE = {
    "Display": ((96, 101, -2.4), (50, 53, -1.2), "Light", "The page's title"),
    "Title": ((60, 66, -1.2), (38, 42, -0.76), "Light", "A section's title"),
    "Heading": ((27, 35, -0.2), (23, 30, -0.1), "Regular", "A step, a fact, a question"),
    "Lead": ((22, 34, 0), (19, 30, 0), "Regular", "The first lines of a section"),
    "Body": ((18, 28, 0), (17, 27, 0), "Regular", "Text"),
    "Small": ((15, 23, 0.1), (15, 23, 0.1), "Regular", "Notes and second lines"),
    "Name": ((19, 26, 0), (19, 26, 0), "Medium", "An app\u2019s name"),
    "Label": ((17, 24, 0), (17, 24, 0), "Medium", "Buttons, names, links"),
    "Code": ((14, 24, 0), (14, 23, 0), "Regular", "The install line"),
}
FONT, MONO = "Ubuntu", "Cascadia Mono"
SPACE = [4, 8, 12, 16, 24, 32, 48, 64, 96, 128]
CORNER = {"small": 6, "medium": 10, "large": 16}


def R(name, field=None):
    return {"$ref": name, "field": field} if field else {"$ref": name}


class Sketch:
    """The commands of a phase, and what the earlier ones made."""

    def __init__(self):
        self.steps, self.known, self.n, self.phase, self.file = [], {}, 0, 0, None
        self.vars = {}

    def do(self, command, params, name=None):
        self.n += 1
        name = name or f"s{self.n}"
        self.steps.append({"command": command, "params": params, "as": name})
        return R(name)

    def var(self, name):
        return {"$var": self.vars[name]}

    def props(self, props):
        """Colours by their token's name; spacing and corners are bound to theirs afterwards."""
        out, binds = {}, []
        for key, value in props.items():
            if key in ("fill", "stroke") and isinstance(value, str) and value != "none" and not value.startswith("#"):
                value = self.var(value)
            if key in ("gap", "crossGap") and value in SPACE:
                binds.append((key, f"space/{value}"))
            if key == "padding":
                sides = [value] * 4 if isinstance(value, int) else list(value)
                value = sides
                for side, v in zip(("paddingTop", "paddingRight", "paddingBottom", "paddingLeft"), sides):
                    if v in SPACE:
                        binds.append((side, f"space/{v}"))
            if key == "cornerRadius" and value in CORNER:
                binds.append((key, f"corner/{value}"))
                value = CORNER[value]
            out[key] = value
        return out, binds

    def node(self, kind, parent, name, w=None, h=None, x=0, y=0, extra=None, **props):
        if kind in ("frame", "component"):
            props.setdefault("fill", "none")
            props.setdefault("clip", False)
        props, binds = self.props(props)
        params = {"type": kind, "x": x, "y": y, "select": False, "name": name, "props": props, **(extra or {})}
        if parent is not None:
            params["parent"] = parent
        if w is not None:
            params["width"] = w
        if h is not None:
            params["height"] = h
        node = self.do("node.create", params)
        for field, var in binds:
            self.do("variable.bind", {"ids": [node], "field": field, "variable": self.vars[var]})
        return node

    def frame(self, parent, name, w=None, h=None, **props):
        return self.node("frame", parent, name, w, h, **props)

    def row(self, parent, name, w=None, h=None, **props):
        props = {"layout": "horizontal", "sizingH": "fixed" if w else "hug", "sizingV": "fixed" if h else "hug", **props}
        return self.node("frame", parent, name, w, h, **props)

    def column(self, parent, name, w=None, h=None, **props):
        props = {"layout": "vertical", "sizingH": "fixed" if w else "hug", "sizingV": "fixed" if h else "hug", **props}
        return self.node("frame", parent, name, w, h, **props)

    def text(self, parent, chars, style, fill="text", name=None, w=None, balance=False, underline=False, **props):
        if w:
            props.setdefault("textAutoResize", "height")
        node = self.node("text", parent, name or chars[:32], w, None, extra={"text": chars}, fill=fill, **props)
        self.do("style.apply", {"ids": [node], "style": style})
        if props.get("sizingH") == "fill":
            self.do("node.set", {"ids": [node], "sizingH": "fill", "textAutoResize": "height"})
        if balance:
            self.do("text.wrapStyle", {"ids": [node], "style": "balance"})
        if underline:
            self.do("text.decoration", {"ids": [node], "decoration": "underline"})
        return node

    def set(self, node, **props):
        props, binds = self.props(props)
        self.do("node.set", {"ids": [node], **props})
        for field, var in binds:
            self.do("variable.bind", {"ids": [node], "field": field, "variable": self.vars[var]})

    def picture(self, parent, path, w, h, name, x=0, y=0, **props):
        node = self.do("image.place", {"path": str(path), "x": x, "y": y, "width": w, "height": h, "parent": parent, "name": name, "mode": "fill"})
        node = R(node["$ref"], "id")
        if props:
            self.set(node, **props)
        return node

    def drawing(self, parent, path, x, y, name):
        """An SVG as layers of the file."""
        node = R(self.do("file.import", {"path": str(path), "x": 0, "y": 0})["$ref"])
        self.do("node.reparent", {"ids": [node], "parent": parent})
        self.do("node.set", {"ids": [node], "name": name, "x": x, "y": y, "fill": "none", "clip": False})
        return node

    def copy(self, component, parent, name=None, props=None, styles=None, **sets):
        """`styles`, {text's name: style}: a text whose words change keeps the sizes of the wide page, until its style is applied again."""
        node = self.do("instance.create", {"component": component, "parent": parent, "x": 0, "y": 0})
        if props:
            self.do("instance.setProperties", {"ids": [node], "properties": props})
        for layer, style in (styles or {}).items():
            found = R(self.do("node.find", {"root": node, "name": layer, "type": "text", "limit": 1})["$ref"], "ids/0")
            self.do("style.apply", {"ids": [found], "style": style})
        if name:
            sets["name"] = name
        if sets:
            self.set(node, **sets)
        return node

    def mode(self, node, collection, mode):
        self.do("variable.setMode", {"ids": [node], "collection": self.vars["@" + collection], "mode": mode})

    def variants(self, name, made, texts=()):
        """One component set out of `made`, a list of ("Kind=Primary, State=Rest", component, {text's name: layer})."""
        ids = [c for _, c, _ in made]
        if len(made) > 1:
            box = R(self.do("component.combineVariants", {"ids": ids})["$ref"], "id")
            self.do("node.set", {"ids": [box], "name": name, "layout": "vertical", "gap": 24, "padding": 24, "sizingH": "hug", "sizingV": "hug", "fill": "none"})
        else:
            box = ids[0]
            self.do("node.set", {"ids": [box], "name": name})
        for prop, default in texts:
            self.do("component.addProperty", {"id": box, "name": prop, "type": "text", "default": default, "layer": made[0][2][prop]})
            for _, _, layers in made[1:]:
                if prop in layers:
                    self.do("component.bindProperty", {"layer": layers[prop], "property": prop})
        self.made = {key: c for key, c, _ in made}
        return box

    def run(self, quiet=False):
        """Runs the commands so far as one phase on the file."""
        self.phase += 1

        def resolved(value):
            if isinstance(value, dict):
                if value.get("$ref") in self.known:
                    found = self.known[value["$ref"]]
                    for part in (value.get("field") or "id").split("/"):
                        found = found[int(part)] if isinstance(found, list) else found[part]
                    return found
                return {k: resolved(v) for k, v in value.items()}
            return [resolved(v) for v in value] if isinstance(value, list) else value

        script = WORK / f"phase{self.phase}.json"
        out = WORK / f"phase{self.phase}.figcraft"
        steps = resolved(self.steps)
        script.write_text(json.dumps([{"command": "command.batch", "params": {"label": f"Landing {self.phase}", "onError": "continue", "commands": steps}}],
                                     ensure_ascii=False), encoding="utf-8")
        args = [CLI, "run", str(script), "--out", str(out)] + (["--in", str(self.file)] if self.file else [])
        done = subprocess.run(args, capture_output=True, text=True, encoding="utf-8", timeout=100)
        line = next((text for text in done.stdout.splitlines() if text.startswith("{")), None)
        if not line:
            sys.exit(done.stdout[-1500:] + done.stderr[-1500:])
        answer = json.loads(line)
        if not isinstance(answer.get("result"), list):
            sys.exit(line[:1500])
        failed = 0
        for result in answer["result"]:
            step = self.steps[result["step"]]
            if result["ok"]:
                self.known[step["as"]] = result["result"]
            else:
                failed += 1
                if failed <= 12:
                    print("  !", step["command"], json.dumps(step["params"], ensure_ascii=False)[:150], "->", result["error"][:200])
        print(f"phase {self.phase}: {len(steps)} steps, {failed} failed")
        self.steps, self.file = [], out
        return failed


APPS, ASSISTANTS = words.apps(), words.assistants()
SAID = {code: words.words(code) for code in words.LANGUAGES}
EN = SAID["en"]
WORKS = [("Badge", "vectorcraft"), ("Photos", "photocraft"), ("Letter", "wordcraft"), ("PDF", "pdfcraft")]


# ---------------------------------------------------------------- the design system


def tokens(k):
    colours = k.do("variable.createCollection", {"name": "Colour", "modes": ["Light", "Night"]}, "c_colour")
    names = k.do("variable.createCollection", {"name": "Names", "modes": ["Default"]}, "c_names")
    scale = k.do("variable.createCollection", {"name": "Scale", "modes": ["Wide", "Phone"]}, "c_scale")
    k.vars.update({"@Colour": colours, "@Names": names, "@Scale": scale})

    def new(collection, name, kind, values, use, key=None):
        k.vars[key or name] = k.do("variable.create", {"collection": collection, "name": name, "type": kind, "values": values, "description": use})
    for name, (light, dark, use) in COLOURS.items():
        new(colours, f"colour/{name}", "color", {"Light": light, "Night": dark}, use, name)
    for ident, name, colour, _ in APPS:
        new(names, f"app/{ident}", "color", {"Default": colour}, f"{name}'s bar, as in the panel")
    for ident, name, colour in ASSISTANTS:
        new(names, f"assistant/{ident}", "color", {"Default": colour}, f"{name}'s dot and lines, as in the panel")
    for step in SPACE:
        new(scale, f"space/{step}", "number", {"Wide": step, "Phone": step}, "A step of the spacing scale")
    for name, value in CORNER.items():
        new(scale, f"corner/{name}", "number", {"Wide": value, "Phone": value}, "A corner")
    for name, (wide, phone, style, use) in TYPE.items():
        for i, field in enumerate(("size", "line", "tracking")):
            new(scale, f"type/{name.lower()}/{field}", "number", {"Wide": wide[i], "Phone": phone[i]}, use)
    for name, (wide, phone, style, use) in TYPE.items():
        specimen = k.node("text", None, name, extra={"text": name}, fontFamily=MONO if name == "Code" else FONT, fontStyle=style,
                          fontSize=wide[0], lineHeight=wide[1], letterSpacing=wide[2])
        k.do("style.create", {"type": "text", "name": name, "from": specimen, "description": use})
        k.do("edit.delete", {"ids": [specimen]})
        for field, var in (("fontSize", "size"), ("lineHeight", "line"), ("letterSpacing", "tracking")):
            k.do("style.bind", {"style": name, "field": field, "variable": k.vars[f"type/{name.lower()}/{var}"]})


def foundations(k):
    page = k.column(None, "Foundations", 1440, fill="paper", padding=[96, 80, 96, 80], gap=64)
    k.text(page, "Craft MCP Hub, the landing page", "Title", "strong")
    k.text(page, "An octopus in a dark sea, whose arms bring up the tools and the work. From the icon: jade, ivory paper and ink, flat, engraved. The type is the control panel\u2019s own, Ubuntu. "
                 "Every colour, size, space and corner here is a variable, with the name it has in the page\u2019s CSS.", "Lead", "text", w=900)
    for title, mode in (("Colours, light", "Light"), ("Colours, night", "Night")):
        box = k.column(page, title, 1280, fill="paper", gap=16, padding=[24, 0, 24, 0])
        k.mode(box, "Colour", mode)
        k.text(box, title, "Heading", "strong")
        grid = k.row(box, "Swatches", 1280, wrap=True, gap=16, crossGap=16, fill="paper")
        for name, (light, dark, use) in COLOURS.items():
            cell = k.column(grid, name, 200, gap=4)
            k.node("rectangle", cell, "Swatch", 200, 56, fill=name, stroke="line", strokeWeight=1, strokeAlign="inside", cornerRadius="small")
            k.text(cell, name, "Label", "strong")
            k.text(cell, f"{light if mode == 'Light' else dark}\n{use}", "Small", "muted", w=200)
    box = k.column(page, "Type", 1280, gap=24)
    k.text(box, "Type", "Heading", "strong")
    for name, (wide, phone, style, use) in TYPE.items():
        line = k.row(box, name, gap=32, crossAlign="center")
        k.text(line, f"{name}\n{use}\n{wide[0]}/{wide[1]}, on a phone {phone[0]}/{phone[1]}", "Small", "muted", w=300)
        k.text(line, "irm https://\u2026 | iex" if name == "Code" else "Ask your AI", name, "strong")
    box = k.column(page, "Space and corners", 1280, gap=24)
    k.text(box, "Space and corners", "Heading", "strong")
    line = k.row(box, "Space", gap=24, crossAlign="max")
    for step in SPACE:
        cell = k.column(line, str(step), gap=8)
        k.node("rectangle", cell, "Step", step, step, fill="jade")
        k.text(cell, str(step), "Small", "muted")
    line = k.row(box, "Corners", gap=24)
    for name, value in CORNER.items():
        cell = k.column(line, name, gap=8)
        k.node("rectangle", cell, "Corner", 96, 64, fill="wash", cornerRadius=name)
        k.text(cell, f"{name}, {value}", "Small", "muted")


def components(k, page):
    """The pieces used more than once; each is a component, and its states are its variants."""
    c = {}
    board = k.column(page, "Components", 1600, fill="paper", padding=64, gap=64)

    def shelf(title, ground="paper"):
        k.text(board, title, "Heading", "strong")
        return k.column(board, title, 1472, fill=ground, padding=24, gap=24, cornerRadius="large")

    # The mark
    box = shelf("Mark: the icon\u2019s octopus, small", "sky")
    piece = k.node("component", box, "Mark", 44, 44)
    k.drawing(piece, WORK / "mark.svg", 0, 0, "Engraving")
    c["mark"] = piece

    # The switch between light and dark
    piece = k.node("component", box, "Theme", 24, 24)
    k.node("ellipse", piece, "Ring", 20, 20, x=2, y=2, fill="none", stroke="on-sky", strokeWeight=2, strokeAlign="inside")
    k.node("vector", piece, "Half", extra={"path": "M12 2 A10 10 0 0 1 12 22 Z"}, fill="on-sky")
    c["theme"] = piece

    # Buttons
    box = shelf("Button", "sky")
    made = []
    for kind in ("Primary", "Quiet"):
        for state in ("Rest", "Hover", "Focus"):
            ring = {"stroke": "on-sky", "strokeWeight": 3, "strokeAlign": "outside"} if state == "Focus" else {}
            b = k.node("component", box, f"Kind={kind}, State={state}", layout="horizontal", padding=4 if ring else 0, sizingH="hug", sizingV="hug", cornerRadius=14, **ring)
            inner = k.row(b, "Body", padding=[16, 24, 16, 24] if kind == "Primary" else [16, 0, 16, 0], crossAlign="center", cornerRadius="medium",
                          fill={"Rest": "go", "Hover": "go-hover", "Focus": "go"}[state] if kind == "Primary" else "none")
            t = k.text(inner, EN["go"], "Label", "on-go" if kind == "Primary" else "on-sky", name="Label",
                       underline=kind == "Quiet" and state != "Hover")
            made.append((f"{kind} {state}", b, {"Label": t}))
    c["button"] = k.variants("Button", made, [("Label", EN["go"])])

    # Choices: which example, which system
    box = shelf("Choice: one of a few, on the sea and on jade", "sea")
    made = []
    for ground, chosen, on, rest in (("Sea", "on-sea", "sea", "on-sea"), ("Jade", "sheet", "on-jade", "on-jade")):
        for state in ("Rest", "Hover", "Chosen", "Focus"):
            ring = {"stroke": "on-sea" if ground == "Sea" else "on-jade", "strokeWeight": 3, "strokeAlign": "inside"} if state == "Focus" else {}
            quiet = ("bubble-hover" if state == "Hover" else "bubble") if ground == "Sea" else ("jade" if state == "Hover" else "jade-deep")
            b = k.node("component", box, f"Ground={ground}, State={state}", layout="horizontal", padding=[12, 16, 12, 16], cornerRadius="small",
                       fill=chosen if state == "Chosen" else quiet, sizingH="hug", sizingV="hug", **ring)
            t = k.text(b, EN["asks"][0][0], "Label", on if state == "Chosen" else rest, name="Label")
            made.append((f"{ground} {state}", b, {"Label": t}))
    c["choice"] = k.variants("Choice", made, [("Label", EN["asks"][0][0])])

    # The conversation
    box = shelf("Bubble: what you ask, and what your assistant answers", "sea")
    made = []
    for who, fill, label in (("You", "bubble", EN["you"]), ("Assistant", "answer", EN["assistant"])):
        b = k.node("component", box, f"Who={who}", 624, layout="vertical", gap=0, padding=[16, 24, 24, 24], cornerRadius="large", fill=fill, sizingH="fixed", sizingV="hug")
        l = k.text(b, label, "Small", "on-sea-note", name="Label", sizingH="fill")
        t = k.text(b, EN["asks"][0][1], "Lead", "on-sea", name="Words", sizingH="fill")
        made.append((who, b, {"Label": l, "Words": t}))
    k.variants("Bubble", made, [("Label", EN["you"]), ("Words", EN["asks"][0][1])])
    c["bubble"] = k.made

    # The sheet the arm holds
    box = shelf("Sheet: the finished work, one for each example and language", "sky")
    made = [(f"{work} {code}", sheet(k, box, i, code), {}) for code in SAID for i, (work, _) in enumerate(WORKS)]
    k.variants("Sheet", made)
    c["sheet"] = k.made

    # Lists
    box = shelf("App: in the list the arms reach into. Held: an arm is on it", "sea")
    made = []
    for width, w in (("Wide", 302), ("Phone", 171)):
        for state in ("Rest", "Held", "Focus"):
            ring = {"stroke": "on-sea", "strokeWeight": 3, "strokeAlign": "outside"} if state == "Focus" else {}
            wide = width == "Wide"
            b = k.node("component", box, f"Width={width}, State={state}", w, layout="horizontal", gap=12, padding=[12, 8, 12, 8], cornerRadius="small", sizingH="fixed", sizingV="hug", **ring)
            bar = k.frame(b, "Mark", 4, 26)
            k.node("rectangle", bar, "Bar", 4, 45 if wide and state == "Held" else 20, y=2, fill="app/photocraft", cornerRadius=2)
            col = k.column(b, "Text")
            k.set(col, sizingH="fill")
            layers = {"Name": k.text(col, "PhotoCraft", "Name", "on-sea", name="Name", sizingH="fill")}
            if wide:
                layers["What"] = k.text(col, APPS[0][3]["en"], "Small", "on-sea" if state == "Held" else "on-sea-soft", name="What", sizingH="fill")
            made.append((f"{width} {state}", b, layers))
    k.variants("App", made, [("Name", "PhotoCraft"), ("What", APPS[0][3]["en"])])
    c["app"] = k.made

    box = shelf("Assistant: with its dot, in the panel\u2019s colours", "sea")
    made = []
    for width, w, gap, left in (("Wide", 302, 12, 8), ("Phone", 171, 8, 0)):
        b = k.node("component", box, f"Width={width}", w, 44, layout="horizontal", gap=gap, padding=[0, 0, 0, left], crossAlign="center", sizingH="fixed", sizingV="fixed")
        k.node("ellipse", b, "Dot", 14, 14, fill="assistant/claude-code")
        made.append((width, b, {"Name": k.text(b, "Claude Code", "Label", "on-sea", name="Name")}))
    k.variants("Assistant", made, [("Name", "Claude Code")])
    c["assistant"] = k.made

    box = shelf("Number: a step\u2019s, on the arm\u2019s sucker")
    b = k.node("component", box, "Number", 66, 66, layout="horizontal", mainAlign="center", crossAlign="center", cornerRadius=33, fill="sheet", stroke=INK, strokeWeight=5, strokeAlign="inside", sizingH="fixed", sizingV="fixed")
    t = k.text(b, "1", "Heading", INK, name="Digit")
    c["number"] = k.variants("Number", [("Number", b, {"Digit": t})], [("Digit", "1")])

    def titled(key, name, ground, head, body, w, title, words, **frame):
        box = shelf(name, ground)
        b = k.node("component", box, name.split(":")[0], w, **{"layout": "vertical", "gap": 8, "sizingH": "fixed", "sizingV": "hug", **frame})
        t = k.text(b, title, "Heading", head, name="Title", sizingH="fill", balance=True)
        d = k.text(b, words, "Body", body, name="Words", sizingH="fill")
        c[key] = k.variants(name.split(":")[0], [(key, b, {"Title": t, "Words": d})], [("Title", title), ("Words", words)])

    titled("step", "Step: what happens", "paper", "strong", "text", 296, *EN["step"][0])
    titled("fact", "Fact: one thing you decide or can count on", "paper", "strong", "text", 405, *EN["fact"][0],
           stroke="strong", strokeWeight=2, strokeSides=[2, 0, 0, 0], strokeAlign="inside", padding=[24, 0, 0, 0])

    def numbered(key, name, ground, head, body, disc, digit, w):
        box = shelf(name, ground)
        b = k.node("component", box, name.split(":")[0], w, layout="horizontal", gap=16, sizingH="fixed", sizingV="hug")
        n = k.frame(b, "Number", 34, 34, cornerRadius=17, fill=disc, layout="horizontal", mainAlign="center", crossAlign="center", sizingH="fixed", sizingV="fixed")
        d = k.text(n, "1", "Label", digit, name="Digit")
        col = k.column(b, "Text", gap=4)
        k.set(col, sizingH="fill")
        t = k.text(col, EN["points"][0][0], "Heading", head, name="Title", sizingH="fill")
        x = k.text(col, EN["points"][0][1], "Body", body, name="Words", sizingH="fill")
        c[key] = k.variants(name.split(":")[0], [(key, b, {"Digit": d, "Title": t, "Words": x})], [("Digit", "1"), ("Title", EN["points"][0][0]), ("Words", EN["points"][0][1])])

    numbered("point", "Point: a note on the panel\u2019s picture", "paper", "strong", "text", "strong", "paper", 396)
    numbered("todo", "To do: a step of the installation", "jade", "on-jade", "on-jade-soft", "sheet", "on-jade", 760)

    # The install line
    box = shelf("Install line", "jade")
    made = []
    for width in ("Wide", "Phone"):
        for state, label in (("Rest", EN["copy"]), ("Copied", EN["copied"]), ("Focus", EN["copy"])):
            ring = {"stroke": "on-jade", "strokeWeight": 3, "strokeAlign": "outside"} if state == "Focus" else {}
            wide = width == "Wide"
            b = k.node("component", box, f"Width={width}, State={state}", 888 if wide else 350, layout="horizontal" if wide else "vertical", gap=16, padding=[12, 12, 12, 24] if wide else 16,
                       crossAlign="center" if wide else "min", cornerRadius="medium", fill="field", sizingH="fixed", sizingV="hug")
            t = k.text(b, words.LINES["Windows"], "Code", "strong", name="Line", sizingH="fill")
            inner = k.row(b, "Copy", padding=[12, 16, 12, 16], cornerRadius="small", fill="wash" if state == "Copied" else "strong", **ring)
            l = k.text(inner, label, "Label", "strong" if state == "Copied" else "paper", name="Copy label")
            made.append((f"{width} {state}", b, {"Line": t, "Copy": l}))
    k.variants("Install line", made, [("Line", words.LINES["Windows"]), ("Copy", EN["copy"])])
    c["line"] = k.made

    # Questions
    box = shelf("Question")
    made = []
    for opened in ("No", "Yes"):
        b = k.node("component", box, f"Open={opened}", 840, layout="vertical", gap=12, padding=[24, 0, 24, 0], stroke="line", strokeWeight=1, strokeSides=[0, 0, 1, 0],
                   strokeAlign="inside", sizingH="fixed", sizingV="hug")
        head = k.row(b, "Question", gap=24, crossAlign="center")
        k.set(head, sizingH="fill")
        t = k.text(head, EN["question"][0][0], "Heading", "strong", name="Question", sizingH="fill")
        sign = k.frame(head, "Sign", 20, 20)
        k.node("rectangle", sign, "Bar", 20, 2, y=9, fill="jade-text")
        if opened == "No":
            k.node("rectangle", sign, "Bar", 2, 20, x=9, fill="jade-text")
        layers = {"Question": t}
        if opened == "Yes":
            layers["Answer"] = k.text(b, EN["question"][0][1], "Body", "text", name="Answer", sizingH="fill")
        made.append((opened, b, layers))
    made.reverse()  # the one with every text first
    c["question"] = k.variants("Question", made, [("Question", EN["question"][0][0]), ("Answer", EN["question"][0][1])])
    return c


def sheet(k, parent, i, code):
    """Ivory paper with an ink edge, as thick as the engraving's; what is on it is flat."""
    (work, app), said = WORKS[i], SAID[code]["sheets"]
    file = said["files"][i]
    s = k.node("component", parent, f"Work={work}, Language={words.LANGUAGES[code]}", 360, 400, fill="sheet", stroke=INK, strokeWeight=3, strokeAlign="inside", cornerRadius="small", clip=True)
    k.node("rectangle", s, "Bar", 5, 28, x=24, y=350, fill=f"app/{app}", cornerRadius=2)
    k.text(s, next(name for ident, name, *_ in APPS if ident == app), "Label", INK, x=40, y=352)
    k.text(s, file, "Small", "#57534A", x=196, y=353, w=140, textAlign="right")
    if work == "Badge":
        k.node("star", s, "Badge", 264, 264, x=48, y=46, fill="jade", extra={}, pointCount=28, innerRadius=0.92)
        k.node("ellipse", s, "Ring", 212, 212, x=74, y=72, stroke=INK, strokeWeight=3, strokeAlign="inside", fill="none")
        k.node("text", s, "Open", 212, None, x=74, y=124, extra={"text": said["badge"][0]}, fill=INK, fontFamily=FONT, fontStyle="Bold", fontSize=54, lineHeight=56, textAlign="center", textAutoResize="height")
        k.node("text", s, "Saturday", 212, None, x=74, y=180, extra={"text": said["badge"][1]}, fill=INK, fontFamily=FONT, fontStyle="Bold", fontSize=36, lineHeight=42, textAlign="center", textAutoResize="height")
    if work == "Photos":
        for i, (sky, sun, far, near) in enumerate((("#BFE3EA", "#FFF6D8", "#5FA9B5", "#EBD9A8"), ("#FAD7A0", "#FFF3D6", "#D98E5F", "#8C5A4A"),
                                                   ("#CFE6D9", "#FFF9E6", "#6DB08A", "#2F7D57"), ("#D9E4F5", "#FFFFFF", "#8FA9CF", "#5673A3"))):
            photo = k.frame(s, f"Photo {i + 1}", 150, 132, x=24 + i % 2 * 162, y=46 + i // 2 * 146, fill=sky, clip=True)
            k.node("ellipse", photo, "Sun", 30, 30, x=100 - 62 * (i % 2), y=20 + 6 * i, fill=sun)
            k.node("vector", photo, "Far", extra={"path": "M0 78 C30 52 52 60 78 74 C104 88 124 58 150 66 L150 132 L0 132 Z"}, fill=far)
            k.node("vector", photo, "Near", extra={"path": "M0 104 C40 86 84 116 150 94 L150 132 L0 132 Z"}, fill=near)
    if work == "Letter":
        k.node("text", s, "Title", 300, None, x=32, y=56, extra={"text": said["letter"][0]}, fill=INK, fontFamily=FONT, fontStyle="Light", fontSize=38, lineHeight=44, textAutoResize="height")
        for y, w in ((120, 296), (140, 250)):
            k.node("rectangle", s, "Words", w, 6, x=32, y=y, fill="sheet-line", cornerRadius=3)
        for y, new, w in ((172, said["letter"][1], 246), (212, said["letter"][2], 180)):
            k.node("rectangle", s, "New", w, 32, x=28, y=y, fill="#CFE6D9", cornerRadius=4)
            k.text(s, new, "Label", INK, x=36, y=y + 4)
        for y, w in ((266, 296), (286, 270), (306, 140)):
            k.node("rectangle", s, "Words", w, 6, x=32, y=y, fill="sheet-line", cornerRadius=3)
    if work == "PDF":
        for n, (x, y) in enumerate(((152, 36), (108, 60), (64, 84))):
            paper = k.frame(s, f"Contract {3 - n}", 168, 236, x=x, y=y, fill="#F7F4EC", stroke=INK, strokeWeight=2, strokeAlign="inside", cornerRadius=4)
            k.text(paper, f"{said['contract']} {3 - n}", "Small", INK, x=16, y=12)
            for j, w in enumerate((136, 120, 130, 96, 136, 110)):
                k.node("rectangle", paper, "Words", w, 5, x=16, y=52 + j * 18, fill="sheet-line", cornerRadius=2)
            k.node("rectangle", paper, "Signature", 60, 2, x=92, y=204, fill=INK)
    return s


# ---------------------------------------------------------------- the page


class Screen:
    """The whole page, wide or on a phone, by night or in light, in one of its languages."""
    found, scenes, drawn, scaled = None, None, {}, []

    def __init__(self, k, c, parent, name, x, code="en", phone=False, night=True, ask=0, system="Windows", still=False, y=0):
        self.k, self.c, self.page, self.code, self.phone, self.night, self.ask, self.system, self.still = k, c, parent, code, phone, night, ask, system, still
        self.said, size = SAID[code], "phone" if phone else "wide"
        self.at = self.found[f"{size}-{code}"]
        self.shot = f"{size}-{code}-{'night' if night else 'light'}"
        self.w, self.side = (390, 20) if phone else (1440, 80)
        self.inner = self.w - 2 * self.side
        self.root = k.column(parent, name, self.w, x=x, y=y, fill="paper", clip=True)
        k.mode(self.root, "Colour", "Night" if night else "Light")
        k.mode(self.root, "Scale", "Phone" if phone else "Wide")

    def whole(self):
        for part in (self.hero, self.apps, self.steps, self.panel, self.facts, self.install, self.questions, self.footer):
            part()

    def band(self, name, fill, gap=48, top=None, bottom=None):
        y = 72 if self.phone else 128
        return self.k.column(self.root, name, self.w, fill=fill, gap=gap, padding=[y if top is None else top, self.side, y if bottom is None else bottom, self.side])

    def drawing(self, parent, name, title):
        """A copy of a scene of the sketch; each different one is a component, on the page Scenes."""
        k, art = self.k, (WORK / "scenes" / f"{name}.svg").read_text(encoding="utf-8")
        if art not in self.drawn:
            w, h = (float(v) for v in re.search(r'width="([\d.]+)" height="([\d.]+)"', art).groups())
            k.do("page.select", {"id": self.scenes})
            piece = k.node("component", self.scenes, f"Scene/{name}", w, h, x=len(self.drawn) % 6 * 1520, y=len(self.drawn) // 6 * 1500, clip=True)
            k.drawing(piece, WORK / "scenes" / f"{name}.svg", 0, 0, "Drawing")
            self.drawn[art] = piece
            k.do("page.select", {"id": self.page})
        return k.copy(self.drawn[art], parent, title, x=0, y=0)

    def octopus(self, parent, shot, ask=0):
        """The sky, the octopus and its arms; the sheet is between the arm and its curl."""
        k, art = self.k, self.found[f"{shot}-surface"]
        self.drawing(parent, f"{shot}-surface-back", "Behind the sheet")
        m = art["sheet"]["m"]
        copy = k.copy(self.c["sheet"][f"{WORKS[ask][0]} {self.code}"], parent, "Sheet", rotation=round(-math.degrees(math.atan2(m[1], m[0])), 3))
        self.scaled.append((copy, math.hypot(m[0], m[1]), m[4], m[5]))
        self.drawing(parent, f"{shot}-surface-front", "Before the sheet")
        tag = art["tag"]
        k.node("text", parent, "The tool\u2019s name", x=tag["x"], y=tag["y"] - 12.5, extra={"text": tag["text"]}, fill=INK, fontFamily=FONT, fontStyle="Medium", fontSize=round(tag["size"], 1), lineHeight=24)

    def header(self, parent):
        k = self.k
        bar = k.row(parent, "Header", self.w, 80, x=0, y=0, padding=[0, self.side, 0, self.side], mainAlign="spaceBetween", crossAlign="center")
        brand = k.row(bar, "Brand", gap=12, crossAlign="center")
        k.copy(self.c["mark"], brand, "Mark")
        k.text(brand, "Craft MCP Hub", "Label", "on-sky")
        right = k.row(bar, "Links", gap=24 if self.phone else 32, crossAlign="center")
        for link in ([] if self.phone else self.said["nav"]) + [next(name for code, name in words.LANGUAGES.items() if code != self.code)]:
            k.text(right, link, "Label", "on-sky")
        k.copy(self.c["theme"], right, "Theme")

    def hero(self):
        k, phone, said = self.k, self.phone, self.said
        shot = self.shot + (f"-{self.ask + 1}" if self.ask else "-asleep" if self.still else "")
        title, lead, _, note, chips, talk, *_, sleep = self.at["hero"]
        hero = k.frame(self.root, "Hero", self.w, round(self.found[f"{shot}-surface"]["h"]), fill="sky", clip=True)
        k.set(hero, sizingH="fixed", sizingV="fixed")
        self.octopus(hero, shot, self.ask)
        self.header(hero)
        box = k.column(hero, "Words", x=self.side, y=title[1], gap=24)
        k.text(box, self.at["lines"]["title"], "Display", "on-sky", name="Title")
        k.text(box, said["lead"], "Lead", "on-sky", name="Lead", w=lead[2] + 1)
        acts = k.row(box, "Actions", gap=28, crossAlign="center")
        k.copy(self.c["button"], acts, "Install", props={"Kind": "Primary", "Label": said["go"]})
        k.copy(self.c["button"], acts, "How", props={"Kind": "Quiet", "Label": said["how"]})
        k.text(box, said["free"] + "\n" + said["unofficial"], "Small", "on-sky-soft", name="Note", w=self.inner if phone else 620)
        picks = k.row(hero, "Examples", chips[2], x=chips[0], y=chips[1], wrap=True, gap=8, crossGap=8, crossAlign="center")
        k.text(picks, said["try"] + ("" if phone else "  "), "Label", "on-sea-note", **({"w": self.inner} if phone else {}))
        for i, (name, *_rest) in enumerate(said["asks"]):
            k.copy(self.c["choice"], picks, name, props={"Ground": "Sea", "State": "Chosen" if i == self.ask else "Rest", "Label": name})
        box = (k.column if phone else k.row)(hero, "Conversation", talk[2], x=talk[0], y=talk[1], gap=16 if phone else 32)
        for who, label, line in (("You", said["you"], said["asks"][self.ask][1]), ("Assistant", said["assistant"], said["asks"][self.ask][2])):
            k.copy(self.c["bubble"][who], box, who, props={"Label": label, "Words": line}, styles={"Words": "Lead"} if phone else None, width=self.inner if phone else 624, sizingH="fixed")
        k.text(hero, said["wake" if self.still else "sleep"], "Label", "on-sea-note", name="Stop or start the movement", x=self.side if phone else self.side + self.inner - 200, y=sleep[1] + 12, w=200, textAlign="left" if phone else "right")

    def apps(self):
        k, phone, said = self.k, self.phone, self.said
        title, lead, *cells = self.at["apps"]
        who, listed, note = self.at["who"]
        box = k.frame(self.root, "The apps", self.w, round(self.found[f"{self.shot}-deep"]["h"]), fill="sea", clip=True)
        k.set(box, sizingH="fixed", sizingV="fixed")
        self.drawing(box, f"{self.shot}-deep-back", "The arms")
        k.text(box, self.at["lines"]["apps"], "Title", "on-sea", name="Title", x=title[0], y=title[1])
        k.text(box, said["apps_lead"], "Lead", "on-sea-soft", name="Lead", x=lead[0], y=lead[1], w=lead[2] + 1)
        grid = k.row(box, "Apps", self.inner, x=self.side, y=cells[0][1], wrap=True, gap=8 if phone else 24, crossGap=4 if phone else 12)
        for ident, name, _, what in APPS:
            state = "Held" if ident == "photocraft" else "Rest"
            cell = k.copy(self.c["app"][f"{'Phone' if phone else 'Wide'} {state}"], grid, name, props={"Name": name} if phone else {"Name": name, "What": what[self.code]}, width=cells[0][2])
            bar = R(k.do("node.find", {"root": cell, "name": "Bar", "limit": 1})["$ref"], "ids/0")
            k.set(bar, fill=f"app/{ident}")
        k.text(box, self.at["lines"]["who"], "Heading", "on-sea", name="Assistants\u2019 title", x=who[0], y=who[1])
        grid = k.row(box, "Assistants", self.inner, x=self.side, y=listed[1], wrap=True, gap=8 if phone else 24, crossGap=0)
        for ident, name, _ in ASSISTANTS:
            cell = k.copy(self.c["assistant"]["Phone" if phone else "Wide"], grid, name, props={"Name": name}, width=cells[0][2])
            dot = R(k.do("node.find", {"root": cell, "name": "Dot", "limit": 1})["$ref"], "ids/0")
            k.set(dot, fill=f"assistant/{ident}")
        k.text(box, said["who_note"], "Body", "on-sea-note", name="Note", x=note[0], y=note[1], w=note[2] + 1)

    def steps(self):
        k, phone, said = self.k, self.phone, self.said
        title, *parts = self.at["steps"]
        box = k.frame(self.root, "What happens", self.w, round(self.found[f"{self.shot}-steps"]["h"]), fill="paper", clip=True)
        k.set(box, sizingH="fixed", sizingV="fixed")
        self.drawing(box, f"{self.shot}-steps-back", "The arm")
        k.text(box, self.at["lines"]["steps"], "Title", "strong", name="Title", x=title[0], y=title[1])
        for i, (head, line) in enumerate(said["step"]):
            (nx, ny, nw, nh), (x, y, w, _), _ = parts[i * 3:i * 3 + 3]
            small = {"width": nw, "height": nh, "cornerRadius": nw / 2, "strokeWeight": 4} if phone else {}
            k.copy(self.c["number"], box, f"Number {i + 1}", props={"Digit": str(i + 1)}, styles={"Digit": "Heading"} if phone else None, x=nx, y=ny, **small)
            k.copy(self.c["step"], box, head, props={"Title": head, "Words": line}, styles={"Title": "Heading", "Words": "Body"} if phone else None, x=x, y=y, width=w)

    def panel(self):
        k, phone, said = self.k, self.phone, self.said
        box = self.band("The panel", "paper", 24 if phone else 48, 0 if phone else 32)
        head = (k.column if phone else k.row)(box, "Head", self.inner, gap=16 if phone else 64, crossAlign="min" if phone else "max")
        k.text(head, said["panel"], "Title", "strong", w=self.inner if phone else 616, balance=True)
        k.text(head, said["panel_lead"], "Lead", "text", w=self.inner if phone else 600)
        row = (k.column if phone else k.row)(box, "Panel", self.inner, gap=24 if phone else 48)
        w, h = (350, 656) if phone else (836, 672)
        shot = k.frame(row, "Picture", w, h, cornerRadius="medium", clip=False)
        k.set(shot, sizingH="fixed", sizingV="fixed")
        picture = f"{'dark' if self.night else 'light'}{'-narrow' if phone else ''}-{self.code}.png"
        k.picture(shot, WORK / "panel" / picture, w, h, "The control panel", cornerRadius="medium", stroke="line", strokeWeight=1, strokeAlign="outside")
        spots = ((185, 142), (185, 208), (185, 370), (185, 505)) if phone else ((166, 184), (786, 180), (634, 344), (264, 478))
        for i, (x, y) in enumerate(spots):
            spot = k.frame(shot, f"Spot {i + 1}", 34, 34, x=x, y=y, cornerRadius=17, fill="strong", stroke="paper", strokeWeight=3, strokeAlign="outside",
                           layout="horizontal", mainAlign="center", crossAlign="center")
            k.set(spot, sizingH="fixed", sizingV="fixed")
            k.text(spot, str(i + 1), "Label", "paper")
        notes = k.column(row, "Notes", self.inner if phone else 396, gap=32)
        again = {"Title": "Heading", "Words": "Body"} if phone else None
        for i, (title, line) in enumerate(said["points"]):
            k.copy(self.c["point"], notes, title, props={"Digit": str(i + 1), "Title": title, "Words": line}, styles=again, width=self.inner if phone else 396)

    def facts(self):
        k, phone, said = self.k, self.phone, self.said
        box = self.band("You decide", "paper", 32 if phone else 48, 0)
        k.text(box, said["facts"], "Title", "strong", w=self.inner, balance=True)
        again = {"Title": "Heading", "Words": "Body"} if phone else None
        grid = k.row(box, "Facts", self.inner, wrap=True, gap=32, crossGap=32 if phone else 48)
        for title, line in said["fact"]:
            k.copy(self.c["fact"], grid, title, props={"Title": title, "Words": line}, styles=again, width=self.inner if phone else 405)

    def install(self):
        k, phone, said = self.k, self.phone, self.said
        first, where, there, honest = said["systems"][self.system]
        box = self.band("Install", "jade", 24 if phone else 48)
        k.text(box, said["install"], "Title", "on-jade", w=self.inner)
        row = (k.column if phone else k.row)(box, "Install", self.inner, gap=48 if phone else 64)
        width = self.inner if phone else 888
        again = {"Title": "Heading", "Words": "Body"} if phone else None
        left = k.column(row, "Steps", width, gap=32)
        tabs = k.row(left, "System", gap=4, padding=4, cornerRadius="medium", fill="jade-deep")
        for system in said["systems"]:
            k.copy(self.c["choice"], tabs, system, props={"Ground": "Jade", "State": "Chosen" if system == self.system else "Rest", "Label": system})
        paste, setup, chat = said["paste"], said["setup"], said["chat"]
        for item in (("1", first, where), ("2", *paste), None, ("3", setup[0], f"{there} {setup[1]}"), ("4", *chat)):
            if item is None:
                k.copy(self.c["line"]["Phone Rest" if phone else "Wide Rest"], left, "Install line", props={"Line": words.LINES[self.system], "Copy": said["copy"]}, width=width)
            else:
                k.copy(self.c["todo"], left, item[1], props={"Digit": item[0], "Title": item[1], "Words": item[2]}, styles=again, width=width)
        side = k.column(row, "Notes", self.inner if phone else 328, gap=32)
        for title, line in (said["need"], (said["tried"], honest), said["read"]):
            note = k.column(side, title, gap=4)
            k.set(note, sizingH="fill")
            k.text(note, title, "Label", "on-jade", sizingH="fill")
            k.text(note, line, "Body", "on-jade", sizingH="fill")

    def questions(self):
        k, phone, said = self.k, self.phone, self.said
        box = self.band("Questions", "paper")
        row = (k.column if phone else k.row)(box, "Questions", self.inner, gap=24 if phone else 64)
        head = k.column(row, "Head", self.inner if phone else 376, gap=16)
        k.text(head, said["questions"], "Title", "strong", sizingH="fill")
        k.text(head, said["questions_lead"], "Body", "muted", sizingH="fill")
        listed = k.column(row, "List", self.inner if phone else 840)
        for i, (question, answer) in enumerate(said["question"]):
            props = {"Open": "Yes" if i == 0 else "No", "Question": question}
            if i == 0:
                props["Answer"] = answer
            again = {"Question": "Heading", **({"Answer": "Body"} if i == 0 else {})} if phone else None
            k.copy(self.c["question"], listed, question, props=props, styles=again, width=self.inner if phone else 840)

    def footer(self):
        k, phone, said = self.k, self.phone, self.said
        box = self.band("Footer", "sea", 32, 64, 64)
        k.text(box, said["footer"][0], "Heading", "on-sea", w=self.inner)
        k.text(box, said["footer"][1], "Body", "on-sea-note", w=self.inner if phone else 760)
        links = k.row(box, "Links", self.inner, wrap=True, gap=32, crossGap=12)
        for link in said["links"]:
            k.text(links, link, "Label", "on-sea")
        k.text(box, said["made"], "Small", "on-sea-note", w=self.inner)


def missing(k, c, parent, x):
    """The page for an address that isn't there: the octopus sleeps, and brings nothing."""
    screen = Screen(k, c, parent, "Page not found", x)
    title, line, home = screen.said["missing"]
    box = k.frame(screen.root, "Not found", 1440, 900, fill="sky", clip=True)
    k.set(box, sizingH="fixed", sizingV="fixed")
    screen.drawing(box, "wide-en-night-empty-surface-back", "The octopus")
    screen.drawing(box, "wide-en-night-empty-surface-front", "The sea")
    screen.header(box)
    said = k.column(box, "Words", 600, x=80, y=200, gap=24)
    k.text(said, title, "Display", "on-sky", w=600, balance=True)
    k.text(said, line, "Lead", "on-sky", w=560)
    k.copy(c["button"], said, "Home", props={"Kind": "Primary", "Label": home})


def social(k, c, parent, x, y, code):
    """The picture shown where the page is shared."""
    screen = Screen(k, c, parent, f"Social card, 1280 \u00d7 640, {words.LANGUAGES[code]}", x, code, y=y)
    card = k.frame(screen.root, "Card", 1280, 640, fill="sky", clip=True)
    k.set(card, sizingH="fixed", sizingV="fixed")
    k.set(screen.root, sizingH="hug")
    shot, factor = "wide-it-night", 1280 / 1440  # without the small arm, which would cross the title
    scene = k.frame(card, "The octopus", 1440, round(screen.found[f"{shot}-surface"]["h"]))
    screen.octopus(scene, shot)
    screen.scaled.append((scene, factor, 0, 582 - screen.found["wide-it"]["sea"] * factor))
    k.copy(c["mark"], card, "Mark", x=64, y=56)
    k.text(card, "Craft MCP Hub", "Heading", "on-sky", x=120, y=61)
    k.text(card, screen.at["lines"]["title"], "Display", "on-sky", name="Title", x=64, y=136)
    k.text(card, SAID[code]["card"], "Lead", "on-sky", name="Note", x=64, y=458, w=500)


def prepare():
    """The small mark, at the size it has on the page, in the work folder."""
    mark = (ROOT / "assets/icons/source/small-sizes/craft-mcp-hub-48.svg").read_text(encoding="utf-8")
    (WORK / "mark.svg").write_text(re.sub(r'<svg([^>]*?) width="[^"]*" height="[^"]*"', r'<svg\1 width="44" height="44"', mark, count=1), encoding="utf-8")


def sheets(file):
    """The sheets as pictures, for the moving sketch."""
    (WORK / "sheets").mkdir(exist_ok=True)

    def take(job):
        work, code = job
        out = WORK / "sheets" / f"{work}-{code}.png"
        subprocess.run([CLI, "export", "-o", str(out), "--page", "Components", "--node", f"Work={work}, Language={words.LANGUAGES[code]}", "--scale", "2", str(file)],
                       capture_output=True, timeout=60, check=True)
        return out.name
    with ThreadPoolExecutor(4) as pool:
        print(*pool.map(take, [(work, code) for work, _ in WORKS for code in SAID]))


def main():
    WORK.mkdir(parents=True, exist_ok=True)
    prepare()
    k = Sketch()
    k.do("file.rename", {"name": "Craft MCP Hub landing"})
    k.do("page.rename", {"id": 1, "name": "Foundations"})
    pages = {name: k.do("page.add", {"name": name}, f"page_{name}") for name in ("Components", "Scenes", "Screens", "States")}
    k.do("page.select", {"id": 1})
    tokens(k)
    foundations(k)
    k.run()
    k.do("page.select", {"id": pages["Components"]})
    c = components(k, pages["Components"])
    k.run()
    if sys.argv[2:] == ["sheets"]:
        sheets(k.file)
        return
    Screen.found = json.loads((WORK / "scenes/layout.json").read_text(encoding="utf-8"))
    Screen.scenes = pages["Scenes"]
    x = 0
    for code, phone, night in (("en", False, True), ("en", False, False), ("it", False, True), ("en", True, True), ("en", True, False), ("it", True, True)):
        name = f"{'Phone' if phone else 'Wide'}, {'night' if night else 'light'}, {words.LANGUAGES[code]}"
        k.do("page.select", {"id": pages["Screens"]})
        Screen(k, c, pages["Screens"], name, x, code, phone, night).whole()
        x += 510 if phone else 1560
        k.run()
    k.do("page.select", {"id": pages["Screens"]})
    for i, code in enumerate(SAID):
        social(k, c, pages["Screens"], x, i * 760, code)
    k.run()
    k.do("page.select", {"id": pages["States"]})
    x = 0
    for ask in (1, 2, 3):
        Screen(k, c, pages["States"], f"Example: {EN['asks'][ask][0]}", x, ask=ask).hero()
        x += 1560
    Screen(k, c, pages["States"], "Asleep: nothing moves", x, still=True).hero()
    missing(k, c, pages["States"], x + 1560)
    x = 0
    for system in ("Mac", "Linux"):
        Screen(k, c, pages["States"], f"Install on {system}", x, system=system, y=1240).install()
        x += 1560
    k.run()
    for node, factor, x, y in Screen.scaled:
        k.do("transform.scale", {"ids": [node], "factor": factor})
        k.do("node.set", {"ids": [node], "x": x, "y": y})
    k.do("page.select", {"id": 1})
    k.run()
    (HERE / "landing.figcraft").write_bytes(k.file.read_bytes())
    print("wrote", HERE / "landing.figcraft", k.file.stat().st_size // 1024, "KB")


if __name__ == "__main__":
    main()
