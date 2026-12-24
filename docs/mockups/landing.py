"""Makes the mockup of the landing page, landing.figcraft, from nothing.

    python docs/mockups/landing.py <work folder>

It writes the arms (engraving.py) and one script of FigCraft commands per phase into the work folder,
runs them with figcraft-cli, without a window, and leaves landing.figcraft next to this file.
The work folder must hold four pictures of the panel first, in panel/: light.png and dark.png, 1000 × 804,
and light-narrow.png and dark-narrow.png, 480 × 900. The panel takes them itself, of its "readme" scene, when
CRAFTHUB_PANEL_DEMO and CRAFTHUB_PANEL_SCREENSHOT are set.
Pages: Foundations (colours, type, spacing), Components, Screens (wide and phone, light and dark, and
the social card) and States. The names of the variables are those of the page's CSS (site/tokens.css).
"""

import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

import engraving

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = r"C:\Program Files\FigCraft\figcraft-cli.exe"
WORK = Path(sys.argv[1]).resolve()

INK, IVORY, JADE = "#0B0B0C", "#EFE9DC", "#1BA572"

# name: (light, dark, what it is for). The panel's own colours (src/bin/crafthub-panel/theme.rs).
COLOURS = {
    "paper": (IVORY, "#121211", "The page"),
    "surface": ("#E6DFD0", "#1C1B19", "What stands on the page: bubbles, open questions"),
    "deep": ("#F7F4EC", "#0B0B0C", "What is written into: the install line"),
    "line": ("#D3CBB9", "#2C2B28", "Rules between rows"),
    "strong": (INK, IVORY, "Titles and names"),
    "text": ("#24221E", "#CFC9BC", "Text"),
    "muted": ("#57534A", "#A39E92", "Second lines and notes"),
    "jade": (JADE, JADE, "The band: hero and install"),
    "jade-deep": ("#179463", "#179463", "A choice on jade, at rest"),
    "on-jade": (INK, INK, "Text on jade"),
    "on-jade-soft": ("#0A3022", "#0A3022", "Second text on jade"),
    "jade-text": ("#0E6E4B", "#3CC48F", "Links and marks on the page"),
    "wash": ("#CFE6D9", "#12291F", "The assistant's answers"),
    "night": (INK, "#0B0B0C", "The dark band: the steps and the footer"),
    "on-night": (IVORY, IVORY, "Text on the dark band"),
    "on-night-soft": ("#A39E92", "#A39E92", "Second text on the dark band"),
    "button": (INK, INK, "The main button, on jade"),
    "button-hover": ("#2A2926", "#2A2926", "The main button under the pointer"),
    "on-button": (IVORY, IVORY, "Text on the main button"),
    "sheet": (IVORY, IVORY, "The sheet the arm holds: paper in both themes"),
    "sheet-line": ("#D3CBB9", "#D3CBB9", "What is drawn on the sheet"),
    "focus": (INK, IVORY, "The ring around what has the keyboard, on the page"),
}

# name: (wide, phone) as (size, line height, tracking), style, use
TYPE = {
    "Display": ((100, 104, -2.6), (52, 56, -1.2), "Light", "The page's title"),
    "Title": ((60, 66, -1.4), (38, 44, -0.7), "Light", "A section's title"),
    "Heading": ((27, 35, -0.2), (23, 30, -0.1), "Regular", "A step, a fact, a question"),
    "Lead": ((22, 34, 0), (19, 30, 0), "Regular", "The first lines of a section"),
    "Body": ((18, 28, 0), (17, 27, 0), "Regular", "Text"),
    "Small": ((15, 23, 0.1), (15, 23, 0.1), "Regular", "Notes and second lines"),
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


# ---------------------------------------------------------------- what the page says

NAV = ["How it works", "The panel", "Install", "Questions"]
UNOFFICIAL = "Unofficial: not made or endorsed by the ArtCraft team."

# The hero's examples: (choice, sheet, what you ask, what your assistant answers).
ASKS = [
    ("Draw a badge", "Badge", "In VectorCraft, make a round badge that says \u201cOpen Saturday\u201d, in our green, and save it on my Desktop.",
     "Done: badge.svg is on your Desktop. Shall I make a version for print too?"),
    ("Brighten photos", "Photos", "In PhotoCraft, brighten the photos in my Holidays folder and save copies as JPG.",
     "Done: four brighter copies are in Holidays. The originals are as they were."),
    ("Fill in a letter", "Letter", "In WordCraft, put the new date and the new address in the invitation.",
     "Done: both are in invitation.docx. Would you like it as a PDF too?"),
    ("Join PDFs", "PDF", "In PdfCraft, join the three contracts into one PDF.",
     "Done: contracts.pdf has all three, one after the other."),
]
STEPS = [
    ("You ask", "In any chat, name the app and say what you need."),
    ("The app starts, out of sight", "It works without a window. Nothing pops up, and nothing has to be open."),
    ("The work is saved", "It goes where you said. Open it, or ask for changes."),
    ("The app stops by itself", "Ten minutes after the last chat that used it has gone, so it takes up no memory."),
]
POINTS = [
    ("Your assistants", "Each has its own colour, with a line for each chat."),
    ("The apps in use", "A thick line is at work now. The bars show how busy each app was in the last hour."),
    ("What needs you", "A problem comes with the button that fixes it."),
    ("The other apps", "Ready for when a chat needs them, or off until you turn them on."),
]
FACTS = [
    ("Choose the files", "An app can open any file you can, until you keep it to the folders you pick. A few apps can\u2019t be kept to folders."),
    ("Watch it work", "Most apps can also work in their own window, open on your screen, so you can follow along and correct things by hand."),
    ("Share, or work apart", "Your chats share the same open documents. Ask one to work apart, and it gets a copy of the app of its own."),
    ("It stays on your computer", "The hub goes online only to check for a new version, to download what you install, and to refresh the list of apps when you ask."),
    ("Only your assistants get in", "Reaching the apps takes a private key kept on your computer, so a web page can\u2019t drive them."),
    ("Easy to take away", "Your assistants\u2019 settings are backed up before they change. Uninstalling leaves your apps and your files as they are."),
]
SYSTEMS = {
    "Windows": ("Open PowerShell", "Type PowerShell in the Start menu and open it.",
                "irm https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/install.ps1 | iex", "It\u2019s in the Start menu.",
                "Tried on Windows with the real apps."),
    "Mac": ("Open Terminal", "Search for Terminal with Spotlight and open it.",
            "curl -fsSL https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/install.sh | sh", "It\u2019s in Applications.",
            "On a Mac it passes its automatic tests, but it hasn\u2019t been tried with the real apps yet. If you try it, tell us how it went."),
    "Linux": ("Open a terminal", "It\u2019s in your app menu.",
              "curl -fsSL https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/install.sh | sh", "It\u2019s in your app menu.",
              "On Linux it passes its automatic tests, but it hasn\u2019t been tried with the real apps yet. If you try it, tell us how it went."),
}
QUESTIONS = [
    ("Is it made by ArtCraft?", "No. Craft MCP Hub is an independent project. It isn\u2019t made or endorsed by the ArtCraft team."),
    ("What does it cost?", "Nothing. It\u2019s free and open source, under the MIT license."),
    ("Does it work with ChatGPT in the browser?", "No: a web page can\u2019t reach the programs on your computer. It works with assistants that run on it, such as Claude Desktop, Codex, Cursor and VS Code."),
    ("Has it been tried on Mac and Linux?", "Not with the real apps yet. Its automatic tests pass on both."),
    ("Can I lose work?", "If a chat asks an app for nothing for 30 minutes, the app stops, and what wasn\u2019t saved is lost. Ask your assistant to save as it goes."),
    ("What is MCP?", "The standard way AI assistants reach other programs. You don\u2019t need to know anything about it."),
    ("Something isn\u2019t working. What now?", "In the panel, open the app\u2019s menu in Details and choose Diagnose. It checks each step and says how to fix what is wrong."),
]


def apps():
    found = []
    for name in ("catalog.toml", "extra-apps.toml"):
        for app in tomllib.loads((ROOT / "assets" / name).read_text(encoding="utf-8"))["apps"]:
            found.append((app["id"], app["name"], "#%02X%02X%02X" % tuple(app["color"])))
    return found


def assistants():
    table = (ROOT / "src/clients/table.rs").read_text(encoding="utf-8")
    found = re.findall(r'id: (?:"([^"]+)"|\w+),\s*name: "([^"]+)",.*?color: \[0x(\w\w), 0x(\w\w), 0x(\w\w)\]', table, re.S)
    return [(name.lower().replace(" ", "-"), name, f"#{r}{g}{b}") for _, name, r, g, b in found]


APPS, ASSISTANTS = apps(), assistants()


# ---------------------------------------------------------------- the design system


def tokens(k):
    colours = k.do("variable.createCollection", {"name": "Colour", "modes": ["Light", "Dark"]}, "c_colour")
    names = k.do("variable.createCollection", {"name": "Names", "modes": ["Default"]}, "c_names")
    scale = k.do("variable.createCollection", {"name": "Scale", "modes": ["Wide", "Phone"]}, "c_scale")
    k.vars.update({"@Colour": colours, "@Names": names, "@Scale": scale})

    def new(collection, name, kind, values, use, key=None):
        k.vars[key or name] = k.do("variable.create", {"collection": collection, "name": name, "type": kind, "values": values, "description": use})
    for name, (light, dark, use) in COLOURS.items():
        new(colours, f"colour/{name}", "color", {"Light": light, "Dark": dark}, use, name)
    for ident, name, colour in APPS:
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
    k.text(page, "From the icon: jade, ivory paper and ink, flat, with engraved drawings. The type is the control panel\u2019s own, Ubuntu. "
                 "Every colour, size, space and corner here is a variable, with the name it has in the page\u2019s CSS.", "Lead", "text", w=900)
    for title, mode in (("Colours, light", "Light"), ("Colours, dark", "Dark")):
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
        k.node("rectangle", cell, "Corner", 96, 64, fill="surface", cornerRadius=name)
        k.text(cell, f"{name}, {value}", "Small", "muted")


def components(k, page):
    """The pieces used more than once; each is a component, and its states are its variants."""
    c = {}
    board = k.column(page, "Components", 1600, fill="paper", padding=64, gap=64)

    def shelf(title, ground="paper"):
        k.text(board, title, "Heading", "strong")
        return k.column(board, title, 1472, fill=ground, padding=24, gap=24, cornerRadius="large")

    # Drawings
    box = shelf("Drawings: the icon\u2019s octopus, and the arms made in its manner (engraving.py)", "jade")
    for name, w, h in (("octopus", 600, 600), ("mark", 44, 44), ("hand", 720, 660), ("hand-front", 720, 660), ("steps", 1440, 200), ("steps-tall", 100, 840)):
        piece = k.node("component", box, f"Drawing/{name}", w, h, clip=name.startswith("steps"))
        k.drawing(piece, WORK / f"{name}.svg", 0, 0, "Engraving")
        c[name] = piece

    # The switch between light and dark
    piece = k.node("component", box, "Theme", 24, 24)
    k.node("ellipse", piece, "Ring", 20, 20, x=2, y=2, fill="none", stroke="on-jade", strokeWeight=2, strokeAlign="inside")
    k.node("vector", piece, "Half", extra={"path": "M12 2 A10 10 0 0 1 12 22 Z"}, fill="on-jade")
    c["theme"] = piece

    # Buttons
    box = shelf("Button", "jade")
    made = []
    for kind in ("Primary", "Quiet"):
        for state in ("Rest", "Hover", "Focus"):
            ring = {"stroke": "on-jade", "strokeWeight": 3, "strokeAlign": "outside"} if state == "Focus" else {}
            b = k.node("component", box, f"Kind={kind}, State={state}", layout="horizontal", padding=4 if ring else 0, sizingH="hug", sizingV="hug", cornerRadius=14, **ring)
            inner = k.row(b, "Body", padding=[16, 24, 16, 24] if kind == "Primary" else [16, 0, 16, 0], crossAlign="center", cornerRadius="medium",
                          fill={"Rest": "button", "Hover": "button-hover", "Focus": "button"}[state] if kind == "Primary" else "none")
            t = k.text(inner, "Install it free", "Label", "on-button" if kind == "Primary" else "on-jade", name="Label",
                       underline=kind == "Quiet" and state != "Hover")
            made.append((f"{kind} {state}", b, {"Label": t}))
    c["button"] = k.variants("Button", made, [("Label", "Install it free")])

    # Choices: which example, which system
    box = shelf("Choice: one of a few, as the panel\u2019s own switch")
    made = []
    for ground, chosen, on, rest in (("Paper", "strong", "paper", "text"), ("Jade", "on-button", "on-jade", "on-jade")):
        for state in ("Rest", "Chosen", "Focus"):
            ring = {"stroke": "focus" if ground == "Paper" else "on-jade", "strokeWeight": 3, "strokeAlign": "inside"} if state == "Focus" else {}
            b = k.node("component", box, f"Ground={ground}, State={state}", layout="horizontal", padding=[8, 16, 8, 16], cornerRadius="small",
                       fill=chosen if state == "Chosen" else "surface" if ground == "Paper" else "none", sizingH="hug", sizingV="hug", **ring)
            t = k.text(b, "Draw a badge", "Label", on if state == "Chosen" else rest, name="Label")
            made.append((f"{ground} {state}", b, {"Label": t}))
    c["choice"] = k.variants("Choice", made, [("Label", "Draw a badge")])

    # The conversation
    box = shelf("Bubble: what you ask, and what your assistant answers")
    made = []
    for who, fill, label in (("You", "surface", "You"), ("Assistant", "wash", "Your assistant")):
        b = k.node("component", box, f"Who={who}", 624, layout="vertical", gap=4, padding=[16, 24, 24, 24], cornerRadius="large", fill=fill, sizingH="fixed", sizingV="hug")
        k.text(b, label, "Small", "muted", sizingH="fill")
        t = k.text(b, ASKS[0][2], "Lead", "strong", name="Words", sizingH="fill")
        made.append((who, b, {"Words": t}))
    k.variants("Bubble", made, [("Words", ASKS[0][2])])
    c["bubble"] = k.made

    # The sheet the arm holds
    box = shelf("Sheet: the finished work, one for each example", "jade")
    made = [(work, sheet(k, box, work, app, file), {}) for work, app, file in
            (("Badge", "vectorcraft", "badge.svg"), ("Photos", "photocraft", "Holidays"), ("Letter", "wordcraft", "invitation.docx"), ("PDF", "pdfcraft", "contracts.pdf"))]
    c["sheet"] = k.variants("Sheet", made)

    # Lists
    box = shelf("Name: an app with its bar, an assistant with its dot, in the panel\u2019s colours")
    made = []
    for kind in ("App", "Assistant"):
        b = k.node("component", box, f"Kind={kind}", 200, 40, layout="horizontal", gap=12, crossAlign="center", sizingH="fixed", sizingV="fixed")
        if kind == "App":
            k.node("rectangle", b, "Mark", 4, 24, fill="app/photocraft", cornerRadius=2)
        else:
            k.node("ellipse", b, "Mark", 14, 14, fill="assistant/claude-code")
        t = k.text(b, "PhotoCraft", "Label", "strong", name="Name")
        made.append((kind, b, {"Name": t}))
    c["name"] = k.variants("Name", made, [("Name", "PhotoCraft")])

    def titled(key, name, ground, head, body, w, title, words, **frame):
        box = shelf(name, ground)
        b = k.node("component", box, name.split(":")[0], w, **{"layout": "vertical", "gap": 8, "sizingH": "fixed", "sizingV": "hug", **frame})
        t = k.text(b, title, "Heading", head, name="Title", sizingH="fill")
        d = k.text(b, words, "Body", body, name="Words", sizingH="fill")
        c[key] = k.variants(name.split(":")[0], [(key, b, {"Title": t, "Words": d})], [("Title", title), ("Words", words)])

    titled("step", "Step: what happens, under its sucker", "night", "on-night", "on-night-soft", 296, *STEPS[0])
    titled("fact", "Fact: one thing you decide or can count on", "paper", "strong", "text", 405, *FACTS[0],
           stroke="strong", strokeWeight=2, strokeSides=[2, 0, 0, 0], strokeAlign="inside", padding=[24, 0, 0, 0])

    def numbered(key, name, ground, head, body, disc, digit, w):
        box = shelf(name, ground)
        b = k.node("component", box, name.split(":")[0], w, layout="horizontal", gap=16, sizingH="fixed", sizingV="hug")
        n = k.frame(b, "Number", 34, 34, cornerRadius=17, fill=disc, layout="horizontal", mainAlign="center", crossAlign="center", sizingH="fixed", sizingV="fixed")
        d = k.text(n, "1", "Label", digit, name="Digit")
        col = k.column(b, "Text", gap=4)
        k.set(col, sizingH="fill")
        t = k.text(col, "Your assistants", "Heading", head, name="Title", sizingH="fill")
        x = k.text(col, POINTS[0][1], "Body", body, name="Words", sizingH="fill")
        c[key] = k.variants(name.split(":")[0], [(key, b, {"Digit": d, "Title": t, "Words": x})], [("Digit", "1"), ("Title", "Your assistants"), ("Words", POINTS[0][1])])

    numbered("point", "Point: a note on the panel\u2019s picture", "paper", "strong", "text", "strong", "paper", 396)
    numbered("todo", "To do: a step of the installation", "jade", "on-jade", "on-jade-soft", "on-button", "on-jade", 760)

    # The install line
    box = shelf("Install line", "jade")
    made = []
    for width in ("Wide", "Phone"):
        for state, label in (("Rest", "Copy"), ("Copied", "Copied"), ("Focus", "Copy")):
            ring = {"stroke": "on-jade", "strokeWeight": 3, "strokeAlign": "outside"} if state == "Focus" else {}
            wide = width == "Wide"
            b = k.node("component", box, f"Width={width}, State={state}", 888 if wide else 350, layout="horizontal" if wide else "vertical", gap=16, padding=[12, 12, 12, 24] if wide else 16,
                       crossAlign="center" if wide else "min", cornerRadius="medium", fill="deep", sizingH="fixed", sizingV="hug")
            t = k.text(b, SYSTEMS["Windows"][2], "Code", "strong", name="Line", sizingH="fill")
            inner = k.row(b, "Copy", padding=[12, 16, 12, 16], cornerRadius="small", fill="wash" if state == "Copied" else "strong", **ring)
            k.text(inner, label, "Label", "strong" if state == "Copied" else "paper", name="Copy label")
            made.append((f"{width} {state}", b, {"Line": t}))
    k.variants("Install line", made, [("Line", SYSTEMS["Windows"][2])])
    c["line"] = k.made

    # Questions
    box = shelf("Question")
    made = []
    for opened in ("No", "Yes"):
        b = k.node("component", box, f"Open={opened}", 840, layout="vertical", gap=12, padding=[24, 0, 24, 0], stroke="line", strokeWeight=1, strokeSides=[0, 0, 1, 0],
                   strokeAlign="inside", sizingH="fixed", sizingV="hug")
        head = k.row(b, "Question", gap=24, crossAlign="center")
        k.set(head, sizingH="fill")
        t = k.text(head, QUESTIONS[0][0], "Heading", "strong", name="Question", sizingH="fill")
        sign = k.frame(head, "Sign", 20, 20)
        k.node("rectangle", sign, "Bar", 20, 2, y=9, fill="jade-text")
        if opened == "No":
            k.node("rectangle", sign, "Bar", 2, 20, x=9, fill="jade-text")
        layers = {"Question": t}
        if opened == "Yes":
            layers["Answer"] = k.text(b, QUESTIONS[0][1], "Body", "text", name="Answer", sizingH="fill")
        made.append((opened, b, layers))
    made.reverse()  # the one with every text first
    c["question"] = k.variants("Question", made, [("Question", QUESTIONS[0][0]), ("Answer", QUESTIONS[0][1])])
    return c


def sheet(k, parent, work, app, file):
    """Ivory paper with an ink edge, as thick as the engraving's; what is on it is flat."""
    s = k.node("component", parent, f"Work={work}", 360, 400, fill="sheet", stroke=INK, strokeWeight=3, strokeAlign="inside", cornerRadius="small", clip=True)
    k.node("rectangle", s, "Bar", 5, 28, x=24, y=350, fill=f"app/{app}", cornerRadius=2)
    k.text(s, next(name for ident, name, _ in APPS if ident == app), "Label", INK, x=40, y=352)
    k.text(s, file, "Small", "#57534A", x=196, y=353, w=140, textAlign="right")
    if work == "Badge":
        k.node("star", s, "Badge", 264, 264, x=48, y=46, fill="jade", extra={}, pointCount=28, innerRadius=0.92)
        k.node("ellipse", s, "Ring", 212, 212, x=74, y=72, stroke=INK, strokeWeight=3, strokeAlign="inside", fill="none")
        k.node("text", s, "Open", 212, None, x=74, y=124, extra={"text": "Open"}, fill=INK, fontFamily=FONT, fontStyle="Bold", fontSize=54, lineHeight=56, textAlign="center", textAutoResize="height")
        k.node("text", s, "Saturday", 212, None, x=74, y=180, extra={"text": "Saturday"}, fill=INK, fontFamily=FONT, fontStyle="Bold", fontSize=36, lineHeight=42, textAlign="center", textAutoResize="height")
    if work == "Photos":
        for i, (sky, sun, far, near) in enumerate((("#BFE3EA", "#FFF6D8", "#5FA9B5", "#EBD9A8"), ("#FAD7A0", "#FFF3D6", "#D98E5F", "#8C5A4A"),
                                                   ("#CFE6D9", "#FFF9E6", "#6DB08A", "#2F7D57"), ("#D9E4F5", "#FFFFFF", "#8FA9CF", "#5673A3"))):
            photo = k.frame(s, f"Photo {i + 1}", 150, 132, x=24 + i % 2 * 162, y=46 + i // 2 * 146, fill=sky, clip=True)
            k.node("ellipse", photo, "Sun", 30, 30, x=100 - 62 * (i % 2), y=20 + 6 * i, fill=sun)
            k.node("vector", photo, "Far", extra={"path": "M0 78 C30 52 52 60 78 74 C104 88 124 58 150 66 L150 132 L0 132 Z"}, fill=far)
            k.node("vector", photo, "Near", extra={"path": "M0 104 C40 86 84 116 150 94 L150 132 L0 132 Z"}, fill=near)
    if work == "Letter":
        k.node("text", s, "Title", 300, None, x=32, y=56, extra={"text": "You\u2019re invited"}, fill=INK, fontFamily=FONT, fontStyle="Light", fontSize=38, lineHeight=44, textAutoResize="height")
        for y, w in ((120, 296), (140, 250)):
            k.node("rectangle", s, "Words", w, 6, x=32, y=y, fill="sheet-line", cornerRadius=3)
        for y, words, w in ((172, "Saturday 9 January, 7 pm", 246), (212, "12 Harbour Street", 180)):
            k.node("rectangle", s, "New", w, 32, x=28, y=y, fill="#CFE6D9", cornerRadius=4)
            k.text(s, words, "Label", INK, x=36, y=y + 4)
        for y, w in ((266, 296), (286, 270), (306, 140)):
            k.node("rectangle", s, "Words", w, 6, x=32, y=y, fill="sheet-line", cornerRadius=3)
    if work == "PDF":
        for i, (x, y) in enumerate(((152, 36), (108, 60), (64, 84))):
            paper = k.frame(s, f"Contract {3 - i}", 168, 236, x=x, y=y, fill="#F7F4EC", stroke=INK, strokeWeight=2, strokeAlign="inside", cornerRadius=4)
            k.text(paper, f"Contract {3 - i}", "Small", INK, x=16, y=12)
            for j, w in enumerate((136, 120, 130, 96, 136, 110)):
                k.node("rectangle", paper, "Words", w, 5, x=16, y=52 + j * 18, fill="sheet-line", cornerRadius=2)
            k.node("rectangle", paper, "Signature", 60, 2, x=92, y=204, fill=INK)
    return s


# ---------------------------------------------------------------- the page


class Screen:
    """The whole page, wide or on a phone, light or dark."""

    def __init__(self, k, c, parent, name, x, phone=False, dark=False, ask=0, system="Windows"):
        self.k, self.c, self.phone, self.dark, self.ask, self.system = k, c, phone, dark, ask, system
        self.w, self.side = (390, 20) if phone else (1440, 80)
        self.inner = self.w - 2 * self.side
        self.root = k.column(parent, name, self.w, x=x, y=0, fill="paper", clip=True)
        k.mode(self.root, "Colour", "Dark" if dark else "Light")
        k.mode(self.root, "Scale", "Phone" if phone else "Wide")

    def whole(self):
        for part in (self.hero, self.conversation, self.plate, self.steps, self.panel, self.facts, self.install, self.questions, self.footer):
            part()

    def band(self, name, fill, gap=48, top=None, bottom=None):
        y = 64 if self.phone else 128
        return self.k.column(self.root, name, self.w, fill=fill, gap=gap, padding=[y if top is None else top, self.side, y if bottom is None else bottom, self.side])

    def header(self, parent):
        k = self.k
        bar = k.row(parent, "Header", self.w, 64 if self.phone else 80, x=0, y=0, padding=[0, self.side, 0, self.side], mainAlign="spaceBetween", crossAlign="center")
        brand = k.row(bar, "Brand", gap=12, crossAlign="center")
        k.copy(self.c["mark"], brand, "Mark")
        k.text(brand, "Craft MCP Hub", "Label", "on-jade")
        right = k.row(bar, "Links", gap=32, crossAlign="center")
        if self.phone:
            menu = k.column(right, "Menu", gap=4, padding=[12, 0, 12, 0])
            for _ in range(3):
                k.node("rectangle", menu, "Bar", 24, 2, fill="on-jade")
            return
        for link in NAV + ["GitHub"]:
            k.text(right, link, "Label", "on-jade")
        k.copy(self.c["theme"], right, "Theme")

    def held(self, parent, x, y, factor):
        """The arm, the sheet in its crook, and the arm's tip over the sheet's corner."""
        k = self.k
        group = k.frame(parent, "The arm at work", 720, 660, x=x, y=y)
        k.copy(self.c["hand"], group, "Arm")
        k.copy(self.c["sheet"], group, "Sheet", props={"Work": ASKS[self.ask][1]}, x=256, y=74, rotation=-4)
        k.copy(self.c["hand-front"], group, "Tip")
        if factor != 1:
            self.scaled.append((group, factor, x, y))

    scaled = []

    def hero(self):
        k, phone = self.k, self.phone
        hero = k.frame(self.root, "Hero", self.w, 1050 if phone else 744, fill="jade", clip=True)
        k.set(hero, sizingH="fixed", sizingV="fixed")
        self.held(hero, *((-56, 622, 0.62) if phone else (720, 80, 1)))
        self.header(hero)
        words = k.column(hero, "Words", self.inner if phone else 720, x=self.side, y=88 if phone else 116, gap=24)
        k.text(words, "Ask your AI.\nIt works in your\nArtCraft apps.", "Display", "on-jade", name="Title", w=self.inner if phone else 760)
        k.text(words, "Craft MCP Hub connects PhotoCraft, VectorCraft and the rest to the AI assistant on your computer. "
                      "Say what you need, and it\u2019s done in the app.", "Lead", "on-jade", name="Lead", w=self.inner if phone else 610)
        acts = k.row(words, "Actions", gap=32, crossAlign="center")
        k.copy(self.c["button"], acts, "Install", props={"Kind": "Primary", "Label": "Install it free"})
        k.copy(self.c["button"], acts, "How", props={"Kind": "Quiet", "Label": "See how it works"})
        note = "For Windows, Mac and Linux. Free and open source.\n" + UNOFFICIAL
        if phone:
            note = note.replace("Linux. ", "Linux.\n").replace("endorsed ", "endorsed\n")
        k.text(words, note, "Small", "on-jade-soft", name="Note", w=self.inner if phone else 600)

    def conversation(self):
        k, phone = self.k, self.phone
        box = self.band("Conversation", "paper", 24, 32, 0)
        picks = k.row(box, "Examples", self.inner, wrap=True, gap=8, crossGap=8, crossAlign="center")
        k.text(picks, "Try asking:", "Label", "muted", **({"w": self.inner} if phone else {}))
        for i, (name, *_rest) in enumerate(ASKS):
            k.copy(self.c["choice"], picks, name, props={"Ground": "Paper", "State": "Chosen" if i == self.ask else "Rest", "Label": name})
        talk = (k.column if phone else k.row)(box, "Talk", self.inner, gap=16 if phone else 32)
        for who, words in (("You", ASKS[self.ask][2]), ("Assistant", ASKS[self.ask][3])):
            k.copy(self.c["bubble"][who], talk, who, props={"Words": words}, styles={"Words": "Lead"} if phone else None, width=self.inner if phone else 624, sizingH="fixed")

    def names(self, parent, kind, items, columns, width, name, x=0, y=0):
        k = self.k
        grid = k.row(parent, name, width, x=x, y=y, wrap=True, gap=0, crossGap=4)
        for i, (ident, label, _) in enumerate(items):
            across = width // columns if not self.phone else (190, 160)[i % 2]
            row = k.copy(self.c["name"], grid, label, props={"Kind": kind, "Name": label}, width=across)
            mark = R(k.do("node.find", {"root": row, "name": "Mark", "limit": 1})["$ref"], "ids/0")
            k.set(mark, fill=f"{kind.lower()}/{ident}")

    def plate(self):
        k, phone = self.k, self.phone
        box = self.band("How it works", "paper", 24 if phone else 48)
        head = (k.column if phone else k.row)(box, "Head", self.inner, gap=16 if phone else 64, crossAlign="min" if phone else "max")
        k.text(head, "One button connects them all.", "Title", "strong", w=self.inner if phone else 616, balance=True)
        k.text(head, "It finds the ArtCraft apps on your computer and adds them to every assistant you choose. "
                     "When you add an app or an assistant later, it keeps them all in step.", "Lead", "text", w=self.inner if phone else 600)
        if phone:
            k.text(box, f"{len(ASSISTANTS)} assistants", "Heading", "strong")
            self.names(box, "Assistant", ASSISTANTS, 2, self.inner, "Assistants")
            mid = k.frame(box, "Octopus", self.inner, 340)
            k.set(mid, sizingH="fixed", sizingV="fixed")
            octopus = k.copy(self.c["octopus"], mid, "Octopus")
            self.scaled.append((octopus, 0.58, 1, -4))
            k.text(box, f"{len(APPS)} apps", "Heading", "strong")
            self.names(box, "App", APPS, 2, self.inner, "Apps")
        else:
            plate = k.frame(box, "Plate", self.inner, 600)
            k.set(plate, sizingH="fixed", sizingV="fixed")
            k.text(plate, f"{len(ASSISTANTS)} assistants", "Heading", "strong", x=0, y=0)
            k.text(plate, f"{len(APPS)} apps", "Heading", "strong", x=890, y=0)
            self.lines(plate)
            k.copy(self.c["octopus"], plate, "Octopus", x=246, y=4)
            self.names(plate, "Assistant", ASSISTANTS, 1, 200, "Assistants", 0, 56)
            self.names(plate, "App", APPS, 2, 390, "Apps", 890, 56)
        k.text(box, "The assistant has to run on your computer. One that only runs in a web browser, like ChatGPT on the web, can\u2019t reach your apps.",
               "Body", "muted", w=self.inner if phone else 760)

    def lines(self, plate):
        """One line for each chat, as on the panel's map: from the assistants to the arms, and on to the apps."""
        k = self.k
        left = 76  # the middle of the first name, on the plate; the others follow every 44
        for ident, row, (x, y), wide in (("claude-code", 0, (350, 170), 4), ("claude-code", 0, (346, 190), 2), ("claude-desktop", 1, (300, 350), 4),
                                         ("codex", 4, (296, 366), 3), ("vs-code", 3, (298, 358), 2), ("gemini-cli", 6, (326, 460), 3)):
            y0 = left + row * 44
            x0 = 172 if ident == "claude-desktop" else 150
            k.node("vector", plate, f"Line {ident}", extra={"path": f"M{x0} {y0} C{x0 + 90} {y0} {x - 90} {y} {x} {y}"}, fill="none", stroke=f"assistant/{ident}", strokeWeight=wide, strokeCap="round")
        for ident, row, (x, y), wide in (("claude-code", 0, (792, 196), 4), ("claude-desktop", 0, (794, 202), 2), ("claude-code", 2, (796, 208), 2),
                                         ("codex", 4, (792, 372), 3), ("claude-desktop", 7, (790, 380), 4), ("gemini-cli", 9, (668, 510), 3)):
            y1 = left + row * 44
            k.node("vector", plate, f"Line {ident}", extra={"path": f"M{x} {y} C{x + 60} {y} {800 if x > 700 else 780} {y1} 878 {y1}"}, fill="none", stroke=f"assistant/{ident}", strokeWeight=wide, strokeCap="round")

    def steps(self):
        k, phone = self.k, self.phone
        if phone:
            box = k.frame(self.root, "What happens", self.w, 1060, fill="night", clip=True)
            k.set(box, sizingH="fixed", sizingV="fixed")
            k.text(box, "What happens when you ask", "Title", "on-night", x=20, y=64, w=350, balance=True)
            k.copy(self.c["steps-tall"], box, "Arm", x=0, y=170)
            for i, (title, words) in enumerate(STEPS):
                k.text(box, str(i + 1), "Heading", INK, x=30, y=271 + i * 188, w=40, textAlign="center", name="Digit")
                k.copy(self.c["step"], box, title, props={"Title": title, "Words": words}, styles={"Title": "Heading", "Words": "Body"}, x=112, y=268 + i * 188, width=258)
            return
        box = k.frame(self.root, "What happens", self.w, 700, fill="night", clip=True)
        k.set(box, sizingH="fixed", sizingV="fixed")
        k.text(box, "What happens when you ask", "Title", "on-night", x=80, y=112)
        k.copy(self.c["steps"], box, "Arm", x=0, y=222)
        for i, ((title, words), y) in enumerate(zip(STEPS, (326, 344, 316, 328))):
            k.text(box, str(i + 1), "Heading", INK, x=96 + i * 328, y=y - 18, w=40, textAlign="center", name="Digit")
            k.copy(self.c["step"], box, title, props={"Title": title, "Words": words}, x=80 + i * 328, y=446)

    def panel(self):
        k, phone = self.k, self.phone
        box = self.band("The panel", "paper", 24 if phone else 48)
        head = (k.column if phone else k.row)(box, "Head", self.inner, gap=16 if phone else 64, crossAlign="min" if phone else "max")
        k.text(head, "See who is working on what.", "Title", "strong", w=self.inner if phone else 616, balance=True)
        k.text(head, "The control panel shows your assistants, the apps they work in, and what needs you.", "Lead", "text", w=self.inner if phone else 600)
        row = (k.column if phone else k.row)(box, "Panel", self.inner, gap=24 if phone else 48)
        w, h = (350, 656) if phone else (836, 672)
        shot = k.frame(row, "Picture", w, h, cornerRadius="medium", clip=False)
        k.set(shot, sizingH="fixed", sizingV="fixed")
        picture = f"{'dark' if self.dark else 'light'}{'-narrow' if phone else ''}.png"
        k.picture(shot, WORK / "panel" / picture, w, h, "The control panel", cornerRadius="medium", stroke="line", strokeWeight=1, strokeAlign="outside")
        spots = ((185, 142), (185, 208), (185, 370), (185, 505)) if phone else ((166, 184), (786, 180), (660, 344), (264, 478))
        for i, (x, y) in enumerate(spots):
            spot = k.frame(shot, f"Spot {i + 1}", 34, 34, x=x, y=y, cornerRadius=17, fill="strong", stroke="paper", strokeWeight=3, strokeAlign="outside",
                           layout="horizontal", mainAlign="center", crossAlign="center")
            k.set(spot, sizingH="fixed", sizingV="fixed")
            k.text(spot, str(i + 1), "Label", "paper")
        notes = k.column(row, "Notes", self.inner if phone else 396, gap=32)
        again = {"Title": "Heading", "Words": "Body"} if phone else None
        for i, (title, words) in enumerate(POINTS):
            k.copy(self.c["point"], notes, title, props={"Digit": str(i + 1), "Title": title, "Words": words}, styles=again, width=self.inner if phone else 396)

    def facts(self):
        k, phone = self.k, self.phone
        box = self.band("You decide", "paper", 32 if phone else 48, 0)
        k.text(box, "You decide how far it goes.", "Title", "strong", w=self.inner, balance=True)
        again = {"Title": "Heading", "Words": "Body"} if phone else None
        grid = k.row(box, "Facts", self.inner, wrap=True, gap=32, crossGap=32 if phone else 48)
        for title, words in FACTS:
            k.copy(self.c["fact"], grid, title, props={"Title": title, "Words": words}, styles=again, width=self.inner if phone else 405)

    def install(self):
        k, phone = self.k, self.phone
        first, where, line, there, honest = SYSTEMS[self.system]
        box = self.band("Install", "jade", 24 if phone else 48)
        k.text(box, "Install it in four steps.", "Title", "on-jade", w=self.inner)
        row = (k.column if phone else k.row)(box, "Install", self.inner, gap=48 if phone else 64)
        width = self.inner if phone else 888
        again = {"Title": "Heading", "Words": "Body"} if phone else None
        left = k.column(row, "Steps", width, gap=32)
        tabs = k.row(left, "System", gap=4, padding=4, cornerRadius="medium", fill="jade-deep")
        for system in SYSTEMS:
            k.copy(self.c["choice"], tabs, system, props={"Ground": "Jade", "State": "Chosen" if system == self.system else "Rest", "Label": system})
        todo = (("1", first, where), ("2", "Paste this line and press Enter", "It downloads the latest version, checks it, and puts it in your own folder."), None,
                ("3", "Open Craft MCP Hub and press Set up everything", there + " The button adds every ArtCraft app it finds to your assistants."),
                ("4", "Start a new chat in your assistant", "The apps are there. Name one, and ask."))
        for item in todo:
            if item is None:
                k.copy(self.c["line"]["Phone Rest" if phone else "Wide Rest"], left, "Install line", props={"Line": line}, width=width)
            else:
                k.copy(self.c["todo"], left, item[1], props={"Digit": item[0], "Title": item[1], "Words": item[2]}, styles=again, width=width)
        side = k.column(row, "Notes", self.inner if phone else 328, gap=32)
        for title, words in (("What you need", "Windows 10 or 11, a Mac, or Linux, at least one ArtCraft app, and an AI assistant on your computer. No administrator rights."),
                             ("Has it been tried?", honest), ("Rather read it first?", "The installer is a short script. Read it on GitHub, or see the other ways to install.")):
            note = k.column(side, title, gap=4)
            k.set(note, sizingH="fill")
            k.text(note, title, "Label", "on-jade", sizingH="fill")
            k.text(note, words, "Body", "on-jade", sizingH="fill")

    def questions(self):
        k, phone = self.k, self.phone
        box = self.band("Questions", "paper")
        row = (k.column if phone else k.row)(box, "Questions", self.inner, gap=24 if phone else 64)
        head = k.column(row, "Head", self.inner if phone else 376, gap=16)
        k.text(head, "Questions", "Title", "strong", sizingH="fill")
        k.text(head, "Something else? Ask on GitHub.", "Body", "muted", sizingH="fill")
        listed = k.column(row, "List", self.inner if phone else 840)
        for i, (question, answer) in enumerate(QUESTIONS):
            props = {"Open": "Yes" if i == 0 else "No", "Question": question}
            if i == 0:
                props["Answer"] = answer
            again = {"Question": "Heading", **({"Answer": "Body"} if i == 0 else {})} if phone else None
            k.copy(self.c["question"], listed, question, props=props, styles=again, width=self.inner if phone else 840)

    def footer(self):
        k, phone = self.k, self.phone
        box = self.band("Footer", "night", 32, 64, 64)
        k.text(box, "Craft MCP Hub is unofficial.", "Heading", "on-night", w=self.inner)
        k.text(box, "It isn\u2019t made or endorsed by the ArtCraft team. ArtCraft and the names of its apps belong to their owner, and are used here only to say what this tool works with.",
               "Body", "on-night-soft", w=self.inner if phone else 760)
        links = k.row(box, "Links", self.inner, wrap=True, gap=32, crossGap=12)
        for link in ("GitHub", "Technical details", "What\u2019s new", "Security", "MIT license", "Report a problem"):
            k.text(links, link, "Label", "on-night")
        k.text(box, "Made by Andrian Leah. The octopus is by Roccobot.", "Small", "on-night-soft", w=self.inner)


def menu(k, c, parent, x):
    """The phone's menu, open: it covers the page below the header."""
    screen = Screen(k, c, parent, "Menu open, phone", x, phone=True)
    box = k.frame(screen.root, "Menu open", 390, 620, fill="jade", clip=True)
    k.set(box, sizingH="fixed", sizingV="fixed")
    screen.header(box)
    links = k.column(box, "Links", 350, x=20, y=96)
    for link in NAV + ["GitHub"]:
        row = k.row(links, link, 350, 64, crossAlign="center", stroke="jade-deep", strokeWeight=1, strokeSides=[0, 0, 1, 0], strokeAlign="inside")
        k.text(row, link, "Heading", "on-jade")
    k.text(box, "Dark theme", "Label", "on-jade", x=20, y=452)


def missing(k, c, parent, x):
    screen = Screen(k, c, parent, "Page not found", x)
    box = k.frame(screen.root, "Not found", 1440, 744, fill="jade", clip=True)
    k.set(box, sizingH="fixed", sizingV="fixed")
    screen.header(box)
    k.copy(c["octopus"], box, "Octopus", x=770, y=100)
    words = k.column(box, "Words", 640, x=80, y=220, gap=24)
    k.text(words, "There\u2019s no page here.", "Display", "on-jade", w=640)
    k.text(words, "The address may be old, or mistyped.", "Lead", "on-jade", w=600)
    k.copy(c["button"], words, "Home", props={"Kind": "Primary", "Label": "Go to the start page"})


def social(k, c, parent, x, y):
    """The picture shown where the page is shared."""
    card = k.frame(parent, "Social card, 1280 \u00d7 640", 1280, 640, x=x, y=y, fill="jade", clip=True)
    k.mode(card, "Colour", "Light")
    k.copy(c["octopus"], card, "Octopus", x=690, y=20)
    k.copy(c["mark"], card, "Mark", x=72, y=64)
    k.text(card, "Craft MCP Hub", "Heading", "on-jade", x=128, y=69)
    k.text(card, "Ask your AI.\nIt works in your\nArtCraft apps.", "Display", "on-jade", x=72, y=164, w=760)
    k.text(card, "Free and open source, for Windows, Mac and Linux. Unofficial.", "Lead", "on-jade", x=72, y=528, w=640)


def prepare():
    """The drawings, at the size they have on the page, in the work folder."""
    engraving_args, sys.argv = sys.argv, ["engraving", str(WORK)]
    engraving.main()
    sys.argv = engraving_args
    icons = ROOT / "assets/icons/source"
    octopus = (icons / "craft-mcp-hub-octopus.svg").read_text(encoding="utf-8")
    (WORK / "octopus.svg").write_text(octopus.replace('width="1024" height="1024"', 'width="600" height="600"', 1), encoding="utf-8")
    mark = (icons / "small-sizes/craft-mcp-hub-48.svg").read_text(encoding="utf-8")
    (WORK / "mark.svg").write_text(re.sub(r'<svg([^>]*?) width="[^"]*" height="[^"]*"', r'<svg\1 width="44" height="44"', mark, count=1), encoding="utf-8")


def main():
    WORK.mkdir(parents=True, exist_ok=True)
    prepare()
    k = Sketch()
    k.do("file.rename", {"name": "Craft MCP Hub landing"})
    k.do("page.rename", {"id": 1, "name": "Foundations"})
    pages = {name: k.do("page.add", {"name": name}, f"page_{name}") for name in ("Components", "Screens", "States")}
    k.do("page.select", {"id": 1})
    tokens(k)
    foundations(k)
    k.run()
    k.do("page.select", {"id": pages["Components"]})
    c = components(k, pages["Components"])
    k.run()
    k.do("page.select", {"id": pages["Screens"]})
    screens = pages["Screens"]
    Screen(k, c, screens, "Wide, light", 0).whole()
    Screen(k, c, screens, "Wide, dark", 1560, dark=True).whole()
    k.run()
    Screen(k, c, screens, "Phone, light", 3120, phone=True).whole()
    Screen(k, c, screens, "Phone, dark", 3630, phone=True, dark=True).whole()
    social(k, c, screens, 4140, 0)
    k.run()
    k.do("page.select", {"id": pages["States"]})
    x = 0
    for ask in (1, 2, 3):
        state = Screen(k, c, pages["States"], f"Example: {ASKS[ask][0]}", x, ask=ask)
        state.hero()
        state.conversation()
        x += 1560
    for system in ("Mac", "Linux"):
        state = Screen(k, c, pages["States"], f"Install on {system}", x, system=system)
        state.install()
        x += 1560
    menu(k, c, pages["States"], x)
    missing(k, c, pages["States"], x + 510)
    k.run()
    for node, factor, x, y in Screen.scaled:
        k.do("transform.scale", {"ids": [node], "factor": factor})
        k.do("node.set", {"ids": [node], "x": x, "y": y})
    k.do("page.select", {"id": 1})
    k.run()
    (HERE / "landing.figcraft").write_bytes(k.file.read_bytes())
    print("wrote", HERE / "landing.figcraft")


if __name__ == "__main__":
    main()
