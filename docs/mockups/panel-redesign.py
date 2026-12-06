"""The Craft MCP Hub panel redesign, as a FigCraft script.

Drawn with only what the panel's toolkit (egui) can draw: its own fonts (Ubuntu Light, and Hack,
for which Liberation Mono stands in here), flat fills, rounded rectangles, circles, arcs, cubic
curves and bars. Colours from the icon: jade #1BA572, ivory #EFE9DC, ink #0B0B0C.

The overview is a map of who is using what: the AI assistants on the left, the hub (the octopus)
in the middle, the apps in use on the right, one line per chat in its assistant's colour. Thick
lines are working, thin ones idle, dashed ones broken. The apps not in use wait below.

Pages: 1 the overview, light and dark; 2 every window size; 3 the Details tab; 4 every state of
the overview; 5 its menus.

Run: python panel-redesign.py script.json, then
     figcraft-cli run script.json --out panel-redesign.figcraft"""
import copy
import json
import random
import sys
from pathlib import Path

# The hub's icon, from the repository this script is in.
ICON = (Path(__file__).resolve().parents[2] / "assets/icons/linux/hicolor/256x256/apps/craft-mcp-hub.png").as_posix()
ICON_HASH = "8e8a1f0f36d5af4cbece051bf098e0faf06bd74c6da6db89f4828080e55bf611"
JADE, IVORY, INK = "#1BA572", "#EFE9DC", "#0B0B0C"
BAND_TEXT, BAND_SOFT = "#0C3A29", "#179463"

PALETTES = {
    "light": dict(
        name="Light", window=IVORY, tile="#E6DFD0", popup="#F6F2E9", text=INK, text2="#575349", caption="#6E695F", mono="#575349",
        button="#D7CFBC", button_text=INK, primary=JADE, primary_text=INK, wash="#CFE6D9", wash_text="#0F7A53",
        on="#138A5E", on_text="#0F7A53", off="#8C877C", off_text="#6E695F",
        amber="#B7791F", amber_text="#94600F", red="#B23A35", red_text="#9E302B",
        amber_tint="#EEDFC0", red_tint="#EED8CD", empty="#D3CBB9", ring=IVORY, toast=INK, toast_text=IVORY, shadow="#0B0B0C33",
    ),
    "dark": dict(
        name="Dark", window="#121211", tile="#1C1B19", popup="#262522", text=IVORY, text2="#A39E92", caption="#77736A", mono="#A39E92",
        button="#2A2926", button_text=IVORY, primary=JADE, primary_text=INK, wash="#12291F", wash_text="#3CC48F",
        on=JADE, on_text="#3CC48F", off="#77736A", off_text="#8F8A80",
        amber="#E3B341", amber_text="#E3B341", red="#D9665F", red_text="#E07A73",
        amber_tint="#26210F", red_tint="#2A1714", empty="#2C2B28", ring="#121211", toast=IVORY, toast_text=INK, shadow="#00000088",
    ),
}

ASSISTANTS = [("Claude Code", "#7C5CE0"), ("Claude Desktop", "#D04A8E"), ("Codex", "#3E6FE0")]
COLOR = dict(ASSISTANTS)


def rgb(r, g, b):
    return f"#{r:02X}{g:02X}{b:02X}"


APP_COLOR = {"PhotoCraft": rgb(47, 123, 245), "FigCraft": rgb(2, 218, 150), "SolidCraft": rgb(70, 161, 251), "WordCraft": rgb(63, 95, 224),
             "PdfCraft": rgb(232, 32, 79), "VectorCraft": rgb(232, 87, 63), "LightCraft": rgb(242, 165, 22), "GridCraft": rgb(31, 157, 85)}


def app(name, state, chats=(), graph=None, time=None, problem=None, action=None, status=None, busy=None, check=None):
    return dict(name=name, color=APP_COLOR[name], state=state, chats=list(chats), graph=graph, time=time, problem=problem, action=action,
                status=status, busy=busy, check=check)


# The main scenario: a busy afternoon.
BUSY = dict(
    headline="3 assistants are working in 4 apps",
    sub="PdfCraft stopped unexpectedly, and WordCraft isn't added to Codex yet.",
    figures=[("4", "apps working", None), ("8", "chats", None), ("2", "need you", "red")],
    in_use=[
        app("PhotoCraft", "working", ["Claude Code", "Claude Desktop", "Codex"], "busy", "52 min"),
        app("FigCraft", "idle", ["Claude Code", "Claude Desktop"], "earlier", "1 h 04 min"),
        app("SolidCraft", "working", ["Codex"], "steady", "21 min"),
        app("WordCraft", "working", ["Claude Code"], "busy", "14 min", problem=("amber", "Not added to Codex yet"), action=("Add to Codex", "primary")),
        app("PdfCraft", "failed", ["Claude Code"], "crashed", problem=("red", "Stopped unexpectedly"), action=("Restart", "primary")),
    ],
    not_in_use=[app("VectorCraft", "ready"), app("LightCraft", "off", action=("Turn on", "wash")), app("GridCraft", "new", action=("Add", "primary"))],
    not_installed=11,
)


# ---------------------------------------------------------------- building blocks

def text(chars, size, color, mono=False, name=None, fill_width=False, spacing=None, align=None, opacity=None):
    props = {"fontFamily": "Liberation Mono" if mono else "Ubuntu", "fontStyle": "Regular" if mono else "Light", "fontSize": size, "fill": color}
    if spacing is not None:
        props["letterSpacing"] = spacing
    if fill_width:
        props.update(sizingH="fill", textAutoResize="height")
    if align:
        props["textAlign"] = align
    if opacity is not None:
        props["opacity"] = opacity
    return {"type": "text", "text": chars, "name": name or chars[:32], "props": props}


def frame(name, children=(), layout="horizontal", width=None, height=None, **props):
    p = {"layout": layout, "fill": "none"}
    p.update(props)
    node = {"type": "frame", "name": name, "props": p, "children": [c for c in children if c]}
    if width is not None:
        node["width"] = width
        p.setdefault("sizingH", "fixed")
    if height is not None:
        node["height"] = height
        p.setdefault("sizingV", "fixed")
    p.setdefault("sizingH", "hug")
    p.setdefault("sizingV", "hug")
    return node


def spacer(width=None, height=1):
    return frame("Spacer", width=width, height=height) if width else frame("Spacer", height=height, sizingH="fill")


def dot(color, size=8, ring=False):
    props = {"fill": "none", "stroke": color, "strokeWeight": 1.5, "strokeAlign": "inside"} if ring else {"fill": color}
    return {"type": "ellipse", "name": "Dot", "width": size, "height": size, "props": props}


def spinner(color, size=14):
    return {"type": "ellipse", "name": "Spinner", "width": size, "height": size,
            "props": {"fill": "none", "stroke": color, "strokeWeight": 2, "strokeCap": "round", "arcStart": 0, "arcSweep": 270}}


def floating(node):
    """Over the window, out of its layout."""
    node["props"]["absolute"] = True
    return node


def rect(name, w, h, color, **props):
    p = {"fill": color}
    p.update(props)
    return {"type": "rectangle", "name": name, "width": w, "height": h, "props": p}


def check_mark(color, size=12):
    return {"type": "vector", "name": "Check", "path": f"M 0 {size * 0.55:.1f} L {size * 0.38:.1f} {size * 0.9:.1f} L {size} {size * 0.15:.1f}",
            "props": {"fill": "none", "stroke": color, "strokeWeight": 1.8, "strokeCap": "round", "strokeJoin": "round"}}


def activity(seed, shape, n):
    r = random.Random(seed)
    out = []
    for i in range(n):
        t = i / (n - 1)
        v = {"busy": 0.25 + 0.75 * t ** 1.5, "steady": 0.4, "earlier": (0.75 * (1 - abs(t - 0.45) * 2) if t < 0.8 else 0.0),
             "crashed": (0.3 + 0.5 * t if i < n - 3 else 0.0), "light": 0.18}.get(shape, 0.0)
        out.append(min(1.0, max(0.0, v * (0.55 + 0.9 * r.random()))) if v else 0.0)
    return out


class Panel:
    def __init__(self, key, width, scenario=None):
        self.P, self.key, self.W = PALETTES[key], key, width
        self.S = scenario or BUSY
        self.mode = "wide" if width >= 1200 else "default" if width >= 900 else "narrow" if width >= 600 else "small"
        self.pad = 16 if self.mode == "small" else 24

    def button(self, label, look, height=30, disabled=False):
        P = self.P
        fill, color = {"primary": (P["primary"], P["primary_text"]), "wash": (P["wash"], P["wash_text"]), "plain": (P["button"], P["button_text"]),
                       "band": (INK, IVORY), "band_soft": (BAND_SOFT, INK)}[look]
        extra = {"opacity": 0.45} if disabled else {}
        return frame(f"Button — {label}", [text(label, 13, color)], height=height, padding=[0, 14, 0, 14], cornerRadius=7, fill=fill, mainAlign="center", crossAlign="center", **extra)

    def state_word(self, a):
        P = self.P
        return {
            "working": ("Working", P["on_text"]), "idle": ("Idle", P["text2"]), "failed": ("Failed", P["red_text"]), "starting": ("Starting…", P["text2"]),
            "ready": ("Ready", P["on_text"]), "off": ("Off", P["off_text"]), "new": ("Not added", P["amber_text"]), "other": ("Set up by another tool", P["text2"]),
        }[a["state"]]

    def caption(self, words):
        return text(words, 11, self.P["caption"], spacing=1.2, name=words)

    def graph(self, a, width, height=26, bars=32):
        P = self.P
        values = activity(a["name"], a.get("graph"), bars)
        children = [rect("Minute", 2, max(1, round(v * height)), a["color"] if v else P["empty"], sizingH="fill", cornerRadius=1, opacity=0.9 if v else 1) for v in values]
        return frame("Activity, last hour", children, width=width, height=height, gap=2, crossAlign="max")

    # ---- the band: the icon's jade, with what is happening said in words and the numbers
    def header(self, tab):
        S, mode = self.S, self.mode
        small = mode == "small"
        icon = rect("Icon", 30, 30, "#000000", fills=[{"type": "image", "image": ICON_HASH, "scale_mode": "fill"}], cornerRadius=7)

        # Both tabs the same size in the same place: the open one only changes colour.
        def tab_button(label, active):
            return frame(f"Tab {label}", [text(label, 13.5, INK)], width=92, height=30, cornerRadius=8, fill=IVORY if active else "none", mainAlign="center", crossAlign="center")
        tabs = frame("Tabs", [tab_button("Overview", tab == "overview"), tab_button("Details", tab == "details")], gap=2, padding=[2, 2, 2, 2], cornerRadius=10, fill=BAND_SOFT, crossAlign="center")
        if S.get("no_tabs"):
            tabs = None
        more = frame("Menu ⋯", [text("⋯", 16, INK)], width=32, height=32, cornerRadius=8, fill=IVORY if S.get("menu") == "hub" else BAND_SOFT, mainAlign="center", crossAlign="center")
        top = frame("Top", [icon, text("Craft MCP Hub", 14.5, INK), spacer(10) if not small else None, tabs if not small else None, spacer(), more],
                    gap=10, crossAlign="center", sizingH="fill")

        lines = [text(S["headline"], 23 if small else 28, INK, name="Headline", fill_width=True)]
        if S.get("busy_line"):
            words, step = S["busy_line"]
            lines.append(frame("What the hub is doing", [spinner(INK, 13), text(words, 13.5, INK), text(step, 13.5, BAND_TEXT) if step else None], gap=8, crossAlign="center"))
        elif S.get("sub"):
            lines.append(text(S["sub"], 13.5, BAND_TEXT, name="In words", fill_width=True))
        if S.get("band_actions"):
            lines.append(frame("Actions", [self.button(l, k) for l, k in S["band_actions"]], gap=8, padding=[6, 0, 0, 0]))
        headline = frame("Headline", lines, layout="vertical", gap=6, sizingH="fill")

        def figure(number, words, mark=None):
            label = ([dot(PALETTES["light"][mark], 7)] if mark else []) + [text(words, 12, BAND_TEXT)]
            return frame(f"Figure {words}", [text(number, 26 if small else 30, INK), frame("Label", label, gap=6, crossAlign="center")], layout="vertical", gap=1)
        hero_children = [headline]
        if S.get("figures"):
            parts = []
            for i, f in enumerate(S["figures"]):
                if i:
                    parts.append(rect("Rule", 1, 40, INK, opacity=0.18))
                parts.append(figure(*f))
            hero_children.append(frame("Figures", parts, gap=20 if not small else 16, crossAlign="center"))
        stacked = mode in ("narrow", "small")
        hero = frame("Hero", hero_children, layout="vertical" if stacked else "horizontal", gap=16 if stacked else 32, crossAlign="min" if stacked else "center", sizingH="fill")
        rows = [top, hero]
        if small and tabs:
            rows.append(tabs)
        pad = [14, 16, 18, 16] if small else [16, 24, 24, 24]
        return frame("Band", rows, layout="vertical", gap=18 if not small else 14, padding=pad, fill=JADE, sizingH="fill")

    # ---- the map: assistants, the hub, the apps in use, one line per chat
    def dims(self):
        mw = self.W - 2 * self.pad
        a_w, app_w = {"wide": (236, 600), "default": (196, 440), "narrow": (156, 320)}[self.mode]
        return mw, a_w, app_w

    def assistant_card(self, name, color, width, dim=False, open_=False):
        P = self.P
        apps = sum(name in a["chats"] for a in self.S["in_use"])
        sub = "not working now" if apps == 0 else (f"in {apps} apps" if apps != 1 else "in 1 app")
        body = frame("Text", [text(name, 15 if self.mode != "narrow" else 14, P["text"]), text(sub, 12, P["text2"])], layout="vertical", gap=2)
        props = dict(opacity=0.45) if dim else {}
        fill = P["popup"] if open_ else P["tile"]
        effects = dict(effects=[{"type": "dropShadow", "color": P["shadow"], "offset": [0, 4], "radius": 14}]) if open_ else {}
        return frame(f"Assistant {name}", [dot(color, 14), body], width=width, height=62, gap=11, padding=[0, 14, 0, 14], cornerRadius=12, fill=fill, crossAlign="center", **props, **effects)

    def app_card(self, a, width, height=60, dim=False):
        P = self.P
        problem = a.get("problem")
        tint = {"amber": P["amber_tint"], "red": P["red_tint"]}.get(problem[0] if problem else None, P["tile"])
        word, color = self.state_word(a)
        if a.get("busy"):
            status = [spinner(P["on"], 12), text(a["busy"], 12.5, P["text2"])]
        elif problem:
            status = [text(problem[1], 12.5, P["amber_text"] if problem[0] == "amber" else P["red_text"])]
        elif a.get("check"):
            ok, words = a["check"]
            status = [check_mark(P["on_text"], 10) if ok else text("×", 13, P["red_text"]), text(words, 12.5, P["on_text"] if ok else P["red_text"])]
        elif a.get("status"):
            status = [text(a["status"], 12.5, P["text2"])]
        else:
            status = [text(word, 12.5, color)]
            if self.mode == "wide" and a.get("time"):
                status.append(text(f"· for {a['time']}", 12.5, P["text2"]))
        if self.mode == "small" and a["chats"]:
            status += [spacer(4)] + [dot(COLOR[c], 9) for c in a["chats"]]
        left = frame("Name and state", [text(a["name"], 15.5, P["text"]), frame("State", status, gap=5, crossAlign="center")], layout="vertical", gap=3)
        if a.get("busy"):
            right = None
        elif a.get("action"):
            right = self.button(*a["action"], disabled=self.S.get("working"))
        elif a.get("graph"):
            right = self.graph(a, 120 if self.mode == "wide" else 96)
        else:
            right = None
        props = dict(opacity=0.45) if dim else {}
        return frame(f"App {a['name']}", [rect("App colour", 4, 30, a["color"], cornerRadius=2), left, spacer(), right],
                     width=width, height=height, gap=12, padding=[0, 14, 0, 14], cornerRadius=12, fill=tint, crossAlign="center", **props)

    def map(self):
        P, S = self.P, self.S
        mw, a_w, app_w = self.dims()
        in_use = S["in_use"]
        card_h, gap = 60, 8
        mh = max(len(in_use) * card_h + (len(in_use) - 1) * gap, 3 * 62 + 2 * 18 + 40)
        app_x = mw - app_w
        hub = 60
        hub_cx = a_w + (app_x - a_w) / 2
        hub_cy = mh / 2
        a_h, a_gap = 62, 18
        a_top = (mh - (len(ASSISTANTS) * a_h + (len(ASSISTANTS) - 1) * a_gap)) / 2 - 14
        a_y = {name: a_top + i * (a_h + a_gap) for i, (name, _) in enumerate(ASSISTANTS)}
        top = (mh - (len(in_use) * card_h + (len(in_use) - 1) * gap)) / 2 if in_use else 0
        p_y = {a["name"]: top + i * (card_h + gap) for i, a in enumerate(in_use)}
        focus = S.get("focus")  # an assistant under the pointer: its lines stand out

        strands = [(c, a) for a in in_use for c in a["chats"]]
        per_assistant = {n: [s for s in strands if s[0] == n] for n, _ in ASSISTANTS}
        lines = []
        for k, (client, a) in enumerate(strands):
            i, n = per_assistant[client].index((client, a)), len(per_assistant[client])
            ax, ay = a_w, a_y[client] + a_h / 2 + (i - (n - 1) / 2) * 7
            j, m = a["chats"].index(client), len(a["chats"])
            px, py = app_x, p_y[a["name"]] + card_h / 2 + (j - (m - 1) / 2) * 7
            hy = hub_cy + (k - (len(strands) - 1) / 2) * 3.5
            h1, h2 = hub_cx - hub / 2 + 6, hub_cx + hub / 2 - 6
            b1, b2 = (h1 - ax) * 0.55, (px - h2) * 0.55
            path = (f"M {ax:.1f} {ay:.1f} C {ax + b1:.1f} {ay:.1f} {h1 - b1:.1f} {hy:.1f} {h1:.1f} {hy:.1f} "
                    f"L {h2:.1f} {hy:.1f} C {h2 + b2:.1f} {hy:.1f} {px - b2:.1f} {py:.1f} {px:.1f} {py:.1f}")
            props = {"fill": "none", "stroke": COLOR[client], "strokeCap": "round"}
            if a["state"] == "working":
                props.update(strokeWeight=3, opacity=0.95)
            elif a["state"] == "failed":
                props.update(strokeWeight=1.6, opacity=0.8, dashes=[5, 5])
            else:
                props.update(strokeWeight=1.6, opacity=0.5)
            if focus and client != focus:
                props["opacity"] = 0.12
            lines.append({"type": "vector", "name": f"Chat {client} in {a['name']}", "path": path, "x": 0, "y": 0, "props": props})

        cards = [dict(x=0, y=a_y[n], **self.assistant_card(n, c, a_w, dim=bool(focus and n != focus), open_=(focus == n))) for n, c in ASSISTANTS]
        add = dict(x=14, y=a_y[ASSISTANTS[-1][0]] + a_h + 14, **frame("Add an assistant", [text("+ Add an assistant", 12.5, P["on_text"])], crossAlign="center",
                                                                     padding=[4, 8, 4, 8], cornerRadius=6, fill=P["wash"] if S.get("menu") == "add" else "none"))
        hub_node = dict(x=hub_cx - hub / 2 - 5, y=hub_cy - hub / 2 - 5, **frame("Hub", [rect("Icon", hub, hub, "#000000", fills=[{"type": "image", "image": ICON_HASH, "scale_mode": "fill"}], cornerRadius=16)],
                                                                             padding=[5, 5, 5, 5], cornerRadius=21, fill=P["ring"]))
        focused_apps = {a["name"] for a in in_use if focus in a["chats"]} if focus else None
        apps = [dict(x=app_x, y=p_y[a["name"]], **self.app_card(a, app_w, dim=bool(focus and a["name"] not in focused_apps))) for a in in_use]
        children = lines + [hub_node] + cards + [add] + apps
        if not in_use:
            empty = frame("Nothing in use", [text(S.get("empty", "No chat is working in an app right now."), 13.5, P["text2"])], width=app_w, height=mh - 40,
                          cornerRadius=12, fill=P["tile"], mainAlign="center", crossAlign="center", opacity=0.8)
            children.append(dict(x=app_x, y=20, **empty))
        return frame("Who is using what", children, layout=None, width=mw, height=mh)

    def list_small(self):
        P = self.P
        mw = self.W - 2 * self.pad
        legend = frame("Assistants", [frame(n, [dot(c, 10), text(n, 13, P["text"])], gap=6, crossAlign="center") for n, c in ASSISTANTS],
                       gap=14, crossGap=8, wrap=True, crossAlign="center", sizingH="fill")
        return frame("Apps in use", [legend] + [self.app_card(a, mw, height=62) for a in self.S["in_use"]], layout="vertical", gap=8, sizingH="fill")

    def small_card(self, a, width):
        P = self.P
        word, color = self.state_word(a)
        mark = {"ready": dot(P["on"], 8, ring=True), "off": dot(P["off"], 8, ring=True), "new": dot(P["amber"], 8), "other": dot(P["off"], 8)}.get(a["state"], dot(P["on"], 8, ring=True))
        if a.get("busy"):
            state = [spinner(P["on"], 12), text(a["busy"], 12, P["text2"])]
        else:
            state = [mark, text(word, 12, color)]
        left = frame("Name and state", [text(a["name"], 14.5, P["text"]), frame("State", state, gap=6, crossAlign="center")], layout="vertical", gap=3)
        right = self.button(*a["action"], height=28, disabled=self.S.get("working")) if a.get("action") and not a.get("busy") else None
        return frame(f"App {a['name']}", [rect("App colour", 4, 26, a["color"], cornerRadius=2, opacity=0.8), left, spacer(), right],
                     width=width, height=56, gap=12, padding=[0, 12, 0, 14], cornerRadius=12, fill=P["tile"], crossAlign="center")

    def not_in_use(self):
        S = self.S
        if not S["not_in_use"]:
            return None
        mw = self.W - 2 * self.pad
        n = 1 if self.mode == "small" else 3
        width = (mw - (n - 1) * 12) / n
        title = S.get("not_in_use_title", "NOT IN USE · EACH STARTS WHEN A CHAT NEEDS IT")
        return frame("Not in use", [self.caption(title), frame("Cards", [self.small_card(a, width) for a in S["not_in_use"]], gap=12, crossGap=10, wrap=True, sizingH="fill")],
                     layout="vertical", gap=10, sizingH="fill")

    def not_installed(self):
        P, n = self.P, self.S.get("not_installed")
        if not n:
            return None
        return frame("Not installed", [text("▸", 11, P["text2"]), text(f"Not installed ({n})", 13, P["text"]), text("They show up here as soon as you install them.", 12, P["text2"]),
                                       spacer(), frame("Refresh the list", [text("Refresh the list", 12.5, P["on_text"])])],
                     gap=8, crossAlign="center", sizingH="fill", padding=[4, 2, 0, 2])

    def notice(self):
        P, n = self.P, self.S.get("notice")
        if not n:
            return None
        return frame("Update", [dot(JADE, 9), text(n[0], 13.5, P["text"]), text(n[1], 12, P["text2"]), spacer(),
                                frame("See what's new", [text("See what's new", 12.5, P["on_text"])]), frame("Copy the update command", [text("Copy the update command", 12.5, P["on_text"])]),
                                frame("Later", [text("Later", 12.5, P["text2"])])],
                     gap=14, padding=[0, 16, 0, 16], height=44, cornerRadius=12, fill=P["wash"], crossAlign="center", sizingH="fill")

    def overview(self):
        S = self.S
        if S.get("special") == "looking":
            return frame("Looking", [spinner(JADE, 34), text("This takes a moment.", 13.5, self.P["text2"])], layout="vertical", gap=16, height=420,
                         sizingH="fill", mainAlign="center", crossAlign="center")
        main = [self.notice()]
        if S.get("special") == "first_run":
            main += [self.caption("YOUR AI ASSISTANTS"), frame("Assistants", [frame(n, [dot(c, 11), text(n, 14, self.P["text"])], gap=7, crossAlign="center") for n, c in ASSISTANTS], gap=20)]
        elif S.get("special") != "no_apps":
            if self.mode == "small":
                main += [self.caption("APPS IN USE"), self.list_small()]
            else:
                mw, a_w, app_w = self.dims()
                main += [frame("Headings", [frame("H", [self.caption("ASSISTANTS")], width=a_w), spacer(), frame("H", [self.caption("APPS IN USE")], width=app_w)], sizingH="fill"), self.map()]
        if S.get("special") == "no_apps":
            main.append(text("Using a fork or your own build? Add it with ⋯ › Add a custom app.", 13, self.P["text2"]))
        main += [spacer(height=4), self.not_in_use(), self.not_installed()]
        return frame("Overview body", main, layout="vertical", gap=12, padding=[20, self.pad, 24, self.pad], sizingH="fill")

    # ---- the Details tab: what runs for each app, with every action in its ⋯
    def details(self):
        P = self.P
        blocks = [self.detail_block(d) for d in DETAILS]
        hint = text("For the curious, and for fixing things. Clicking an app in the overview opens it here; every action for an app is in its ⋯.", 12.5, P["text2"], fill_width=True)
        return frame("Details body", [hint] + blocks, layout="vertical", gap=8, padding=[18, self.pad, 24, self.pad], sizingH="fill")

    def detail_block(self, d):
        P = self.P
        a = next(x for x in BUSY["in_use"] + BUSY["not_in_use"] if x["name"] == d["name"])
        word, color = self.state_word(a)
        menu_open = self.S.get("menu") == "app" and d["name"] == "PhotoCraft"
        more = frame("Button ⋯", [text("⋯", 14, P["button_text"])], width=30, height=30, cornerRadius=7, fill=P["wash"] if menu_open else P["button"], mainAlign="center", crossAlign="center")
        head = frame("App line", [
            rect("App colour", 4, 30, a["color"], cornerRadius=2),
            frame("App", [text(a["name"], 15.5, P["text"]), text(d["settings"], 12, P["text2"], name="Files and port (click to change)")], layout="vertical", gap=3, sizingH="fill"),
            text(word, 13, color), more,
        ], gap=12, crossAlign="center", sizingH="fill", padding=[12, 0, 12, 0])
        lines = [head]
        cols = (("RUNS AS", 210), ("USED BY", 250), ("RUNNING FOR", 130), ("MEMORY", 100), ("PROCESS", 90))
        if d.get("engines"):
            lines.append(frame("Columns", [frame("C", [self.caption(t)], width=w) for t, w in cols], gap=12, padding=[0, 0, 2, 16], sizingH="fill"))
        for e in d.get("engines", []):
            who = frame("Used by", [frame(c, [dot(COLOR[c], 8), text(c, 12.5, P["text"])], gap=5, crossAlign="center") for c in e["chats"]], width=250, gap=12, crossAlign="center")
            state_color = P["on_text"] if e["state"] == "working" else (P["red_text"] if e["state"].startswith("crashed") else P["text2"])
            lines.append(frame(f"Engine {e['label']}", [
                frame("Runs as", [text(e["label"], 13, P["text"]), text(e["state"], 12.5, state_color)], width=210, gap=8, crossAlign="center"),
                who,
                frame("Time", [text(e["time"], 12.5, P["text2"])], width=130, crossAlign="center"),
                frame("Memory", [text(e["memory"], 12.5, P["text2"])], width=100, crossAlign="center"),
                frame("Pid", [text(e["pid"], 11.5, P["mono"], mono=True)], width=90, crossAlign="center"),
            ], height=30, gap=12, crossAlign="center", sizingH="fill", padding=[0, 0, 0, 16]))
            for child in e.get("children", []):
                lines.append(frame(f"Program {child[0]}", [
                    frame("Runs as", [spacer(14), text(child[0], 11.5, P["caption"], mono=True)], width=210, gap=6, crossAlign="center"),
                    frame("Used by", width=250, height=1),
                    frame("Time", [text(child[1], 12.5, P["caption"])], width=130, crossAlign="center"),
                    frame("Memory", [text(child[2], 12.5, P["caption"])], width=100, crossAlign="center"),
                    frame("Pid", [text(child[3], 11.5, P["caption"], mono=True)], width=90, crossAlign="center"),
                ], height=26, gap=12, crossAlign="center", sizingH="fill", padding=[0, 0, 0, 16]))
        return frame(f"App details {a['name']}", lines, layout="vertical", padding=[0, 16, 10 if d.get("engines") else 0, 16], cornerRadius=12, fill=P["tile"], sizingH="fill")

    # ---- what floats over the window: menus and the note after an action
    def menu(self, items, width=260):
        """A popup menu. Items: (label, note, tone) with tone '', 'red', 'off', 'head'; '-' is a separator."""
        P = self.P
        rows = []
        for item in items:
            if item == "-":
                rows.append(frame("Separator", [rect("Line", 10, 1, P["empty"], sizingH="fill")], padding=[4, 8, 4, 8], sizingH="fill"))
                continue
            label, note, tone = item
            if tone == "head":
                rows.append(frame("Heading", [self.caption(label)], padding=[8, 12, 4, 12], sizingH="fill"))
                continue
            color = {"red": P["red_text"], "off": P["caption"]}.get(tone, P["text"])
            body = [text(label, 13, color, fill_width=True)]
            if note:
                body.append(text(note, 11, P["caption"], fill_width=True))
            rows.append(frame(f"Item {label}", body, layout="vertical", gap=2, padding=[7, 12, 7, 12], cornerRadius=7, sizingH="fill", fill=P["tile"] if tone == "hover" else "none"))
        return frame("Menu", rows, layout="vertical", width=width, padding=[6, 6, 6, 6], cornerRadius=12, fill=P["popup"],
                     effects=[{"type": "dropShadow", "color": P["shadow"], "offset": [0, 8], "radius": 24}])

    def floating_menu(self, items, width=260):
        return floating(self.menu(items, width))

    def overlays(self):
        P, S = self.P, self.S
        out = []
        m = S.get("menu")
        if m == "hub":
            items = [("Set up new apps (1)", None, "hover"), ("Turn all on", None, ""), ("Turn all off", None, ""), ("Check all", "a full round trip through every app that is on", ""), "-",
                     ("Add a custom app…", "a fork or your own build", ""), "-", ("Language", "English", ""), ("Theme", "the system's: light", ""), "-",
                     ("Uninstall…", "shows what it will do and asks first", "red"), "-", ("Unofficial: not made by ArtCraft · version 1.0.0", None, "off")]
            out.append(dict(x=self.W - 24 - 290, y=60, **self.floating_menu(items, 290)))
        elif m == "add":
            items = [("ON THIS COMPUTER", None, "head"), ("VS Code", "%APPDATA%\\Code\\User\\mcp.json", "hover"), ("Cursor", "~\\.cursor\\mcp.json", ""), "-",
                     ("NOT FOUND ON THIS COMPUTER", None, "head"), ("Gemini CLI", None, ""), ("Windsurf", None, ""), ("Zed", None, ""), "-",
                     ("Another assistant…", "copies what to ask it, so it sets itself up", "")]
            out.append(dict(x=24 + 150, y=112, **self.floating_menu(items, 300)))
        elif m == "assistant":
            items = [("CLAUDE CODE", None, "head"), ("Working in PhotoCraft, WordCraft and PdfCraft; idle in FigCraft", None, "off"), "-",
                     ("Take the apps out of Claude Code", "its chats lose them; nothing else changes", "red")]
            out.append(dict(x=24 + 196 + 8, y=318, **self.floating_menu(items, 300)))
        elif m == "app":
            items = [("Turn off", None, "hover"), ("Restart", None, ""), ("Diagnose", "checks each step and says how to fix it", ""), "-",
                     ("Add to every AI assistant", None, ""), ("Also with the app open", "a second server that works in PhotoCraft's window", ""), "-",
                     ("Files it may use…", "any file you can open", ""), ("Port…", "7801", ""), "-", ("Remove from the hub", "custom apps only", "off")]
            out.append(dict(x=self.W - 24 - 16 - 280, y=420, **self.floating_menu(items, 280)))
        t = S.get("toast")
        if t:
            tone, words, next_, link = t
            mark = check_mark(JADE, 12) if tone == "done" else dot(P["amber"], 9)
            body = [mark, text(words, 13.5, P["toast_text"]), text(next_, 13, P["toast_text"], opacity=0.7) if next_ else None,
                    text(link, 13.5, JADE if self.key == "light" else "#0F7A53") if link else None]
            toast = frame("Note", body, gap=10, padding=[0, 18, 0, 16], height=42, cornerRadius=21, fill=P["toast"], crossAlign="center",
                          effects=[{"type": "dropShadow", "color": P["shadow"], "offset": [0, 6], "radius": 18}])
            out.append(dict(x=S.get("toast_x", 180), y=S["toast_y"], **floating(toast)))
        return out

    def window(self, name, tab="overview"):
        body = self.overview() if tab == "overview" else self.details()
        return frame(name, [self.header(tab), body] + self.overlays(), layout="vertical", width=self.W, cornerRadius=12, clip=True, fill=self.P["window"])


DETAILS = [
    dict(name="PhotoCraft", settings="Any file you can open  ·  port 7801  ·  server running 2 h 10 min", engines=[
        dict(label="Shared", state="working", chats=["Claude Code", "Claude Desktop"], time="52 min", memory="412 MB", pid="4120"),
        dict(label="Private w1", state="idle", chats=["Codex"], time="8 min", memory="236 MB", pid="5216"),
    ]),
    dict(name="FigCraft", settings="Any file you can open  ·  port 7805  ·  window 7705", engines=[
        dict(label="Shared", state="idle", chats=["Claude Code"], time="1 h 04 min", memory="318 MB", pid="4502"),
        dict(label="In the window", state="app open", chats=["Claude Desktop"], time="40 min", memory="—", pid="6120"),
    ]),
    dict(name="SolidCraft", settings="C:\\Users\\Public\\Models  ·  port 7812", engines=[
        dict(label="Shared", state="working", chats=["Codex"], time="21 min", memory="190 MB", pid="7012", children=[("solidcraft-kernel", "21 min", "88 MB", "7020")]),
    ]),
    dict(name="PdfCraft", settings="Any file you can open  ·  port 7804", engines=[
        dict(label="Shared", state="crashed, exit code 3", chats=["Claude Code"], time="—", memory="—", pid="—"),
    ]),
    dict(name="VectorCraft", settings="Any file you can open  ·  port 7802"),
    dict(name="LightCraft", settings="Library: none open  ·  port 7803"),
]


# ---------------------------------------------------------------- the states of the overview

def scenario(**changes):
    s = copy.deepcopy(BUSY)
    s.update(changes)
    return s


ALL_NEW = [app(n, "new", action=("Add", "wash")) for n in ("PhotoCraft", "VectorCraft", "LightCraft", "PdfCraft", "FigCraft", "WordCraft", "GridCraft", "SolidCraft")]
STATES = [
    ("Looking for the apps, the first moment", scenario(headline="Looking for the ArtCraft apps on this computer…", sub=None, figures=None, special="looking",
                                                         in_use=[], not_in_use=[], not_installed=0, no_tabs=True)),
    ("No ArtCraft app on this computer", scenario(headline="No ArtCraft apps on this computer yet", sub="Install one with the ArtCraft launcher: it shows up here by itself, ready to set up.",
                                                  figures=None, band_actions=[("Get the ArtCraft launcher", "band"), ("Look again", "band_soft")], special="no_apps",
                                                  in_use=[], not_in_use=[], not_installed=19, no_tabs=True)),
    ("The first run: apps found, none set up", scenario(headline="Found 8 ArtCraft apps on this computer", sub="Set them all up in one go, or add them one by one below.",
                                                        figures=None, band_actions=[("Set up everything", "band")], special="first_run", in_use=[], not_in_use=ALL_NEW,
                                                        not_in_use_title="FOUND ON THIS COMPUTER", not_installed=11)),
    ("All quiet: apps set up, no chat working", scenario(headline="Nothing is using the apps right now", sub="Each one starts when a chat needs it, and stops when none does.",
                                                         figures=[("0", "apps working", None), ("0", "chats", None)], in_use=[],
                                                         not_in_use=[app(n, "ready") for n in ("PhotoCraft", "FigCraft", "SolidCraft", "WordCraft", "PdfCraft", "VectorCraft")]
                                                         + [app("LightCraft", "off", action=("Turn on", "wash"))], empty="No chat is working in an app right now.")),
    ("The hub at work: its steps in the band, a spinner on the app", scenario(busy_line=("Setting up new apps", "2 of 3"), working=True,
                                                                               not_in_use=[app("VectorCraft", "ready"), app("LightCraft", "off", action=("Turn on", "wash")),
                                                                                           app("GridCraft", "new", busy="Adding…")])),
    ("Done: a note for a few seconds, with what happens next", scenario(not_in_use=[app("VectorCraft", "ready"), app("LightCraft", "off", action=("Turn on", "wash")), app("GridCraft", "ready")],
                                                                         toast=("done", "GridCraft is added.", "It starts with the next chat.", None), toast_y=622, toast_x=300)),
    ("A new version, and what Check all found", scenario(notice=("Craft MCP Hub 1.0.1 is available", "you have 1.0.0"), sub="Checked: every app that is on answers.",
                                                         figures=[("4", "apps working", None), ("8", "chats", None)],
                                                         in_use=[app("PhotoCraft", "working", ["Claude Code", "Claude Desktop", "Codex"], "busy", check=(True, "Works · answered in 0.4 s")),
                                                                 app("FigCraft", "idle", ["Claude Code", "Claude Desktop"], "earlier", check=(True, "Works · 0.3 s")),
                                                                 app("SolidCraft", "working", ["Codex"], "steady", check=(True, "Works · 0.9 s")),
                                                                 app("WordCraft", "working", ["Claude Code"], "busy", check=(True, "Works · 0.5 s"))])),
    ("The other problems, each with its one fix", scenario(sub="Port 7804 is taken by another program; FigCraft runs with older settings.",
                                                           figures=[("3", "apps working", None), ("6", "chats", None), ("2", "need you", "red")],
                                                           in_use=[app("PhotoCraft", "working", ["Claude Code", "Claude Desktop"], "busy"),
                                                                   app("FigCraft", "idle", ["Claude Code"], "earlier", problem=("amber", "Runs with older settings"), action=("Restart", "primary")),
                                                                   app("LightCraft", "working", ["Codex"], "light", status="Library: Holidays 2024 · working", action=("Release", "plain")),
                                                                   app("VectorCraft", "starting", ["Claude Code"], status="Starting…"),
                                                                   app("PdfCraft", "failed", ["Claude Desktop"], problem=("red", "Port 7804 is taken by another program"), action=("Use port 7811", "primary"))],
                                                           not_in_use=[app("WordCraft", "other", action=("Turn on", "wash")), app("GridCraft", "new", action=("Add", "primary"))],
                                                           toast=("problem", "Couldn't restart PdfCraft.", None, "Diagnose"), toast_y=622, toast_x=330)),
]
MENUS = [
    ("The hub's ⋯: its own actions, language, theme, uninstall", scenario(menu="hub"), "overview"),
    ("+ Add an assistant", scenario(menu="add"), "overview"),
    ("An assistant, under the pointer: its lines stand out; clicked, its menu", scenario(menu="assistant", focus="Claude Code"), "overview"),
    ("An app's ⋯ in Details: every action for it", scenario(menu="app"), "details"),
]


# ---------------------------------------------------------------- the pages

LABEL, NOTE = "#EFE9DC", "#D8D2C5"


def label(chars, x, y, size=20, color=LABEL):
    return {"command": "node.create", "params": {"type": "text", "text": chars, "x": x, "y": y, "name": chars[:40],
                                                  "props": {"fontFamily": "Ubuntu", "fontStyle": "Light", "fontSize": size, "fill": color}}}


def window(key, width, name, x, y, tab="overview", scenario=None):
    return {"command": "node.create", "params": dict(x=x, y=y, **Panel(key, width, scenario).window(name, tab))}


def margin(y):
    return {"command": "node.create", "params": {"type": "rectangle", "name": "Margin", "x": 0, "y": y, "width": 10, "height": 10, "props": {"fill": "#3A3B39"}}}


def rehug(tag, names):
    steps = []
    for i, name in enumerate(names):
        steps.append({"command": "node.find", "as": f"{tag}{i}", "params": {"name": name, "type": "FRAME", "limit": 1000}})
        steps.append({"command": "node.set", "params": {"ids": {"$ref": f"{tag}{i}", "field": "ids"}, "sizingV": "hug"}})
    return steps


script = [
    {"command": "file.import", "as": "icon", "params": {"path": ICON}},
    {"command": "page.rename", "params": {"name": "1 · Overview"}},
    {"command": "page.setBackground", "params": {"color": "#3A3B39"}},
    label("Who is using what, at a glance: the assistants on the left, the hub in the middle, the apps they work in on the right.", 0, -120, 26),
    label("One line per chat, in its assistant's colour: thick while working, thin when idle, dashed when broken. The apps not in use wait below.", 0, -76, 16, NOTE),
    label("The band says what is happening in words, with the numbers. Only what needs doing has a button. Everything else is in Details.", 0, -50, 16, NOTE),
    label("Light", 0, 0),
    window("light", 1000, "Overview, light", 0, 40),
    label("Dark", 1100, 0),
    window("dark", 1000, "Overview, dark", 1100, 40),
    {"command": "edit.delete", "params": {"ids": [{"$ref": "icon", "field": "id"}]}},
]
script += rehug("one", ("Overview body", "Overview, "))
script.append(margin(800))
script += [
    {"command": "page.add", "params": {"name": "2 · Every window size"}},
    {"command": "page.setBackground", "params": {"color": "#3A3B39"}},
    label("From a large screen to the smallest window. Below 600 wide the map gives way to a list, with a dot per chat in its assistant's colour.", 0, -60, 26),
]
x = 0
for width, what in ((1440, "1440 · a large screen"), (720, "720 · half a screen"), (480, "480 · the smallest window")):
    script.append(label(what, x, 0))
    script.append(window("light", width, f"Overview at {width}", x, 40))
    x += width + 100
script += rehug("two", ("Overview body", "Overview at "))
script.append(margin(1060))
script += [
    {"command": "page.add", "params": {"name": "3 · Details tab"}},
    {"command": "page.setBackground", "params": {"color": "#3A3B39"}},
    label("Details: what runs for each app, who uses it, for how long, how much memory, as which process. Every action is in the app's ⋯.", 0, -60, 26),
    window("light", 1000, "Details, light", 0, 40, tab="details"),
    window("dark", 1000, "Details, dark", 1100, 40, tab="details"),
]
script += rehug("three", ("Details body", "App details ", "Details, "))
script += [
    {"command": "page.add", "params": {"name": "4 · Every state of the overview"}},
    {"command": "page.setBackground", "params": {"color": "#3A3B39"}},
    label("Every state the overview can be in, from the first moment to the problems.", 0, -60, 26),
]
for i, (what, sc) in enumerate(STATES):
    x, y = (i % 4) * 1100, (i // 4) * 1060
    script.append(label(f"{chr(97 + i)} · {what}", x, y))
    script.append(window("light", 1000, f"State {chr(97 + i)}", x, y + 40, scenario=sc))
script += rehug("four", ("Overview body", "State "))
script.append(margin(2000))
script += [
    {"command": "page.add", "params": {"name": "5 · Menus"}},
    {"command": "page.setBackground", "params": {"color": "#3A3B39"}},
    label("The menus: the hub's own ⋯, adding an assistant, an assistant's menu, and an app's ⋯ in Details.", 0, -60, 26),
]
for i, (what, sc, tab) in enumerate(MENUS):
    x = i * 1100
    script.append(label(what, x, 0))
    script.append(window("light", 1000, f"Menus window {i + 1}", x, 40, tab=tab, scenario=sc))
script += rehug("five", ("Item ", "Overview body", "Details body", "App details ", "Menus window "))
script.append(margin(1040))
script.append({"command": "page.select", "params": {"index": 0}})

json.dump(script, open(sys.argv[1], "w", encoding="utf-8"), ensure_ascii=False)
print("steps:", len(script))
