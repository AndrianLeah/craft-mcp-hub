"""The Craft MCP Hub panel redesign, as a FigCraft script.

Drawn with only what the panel's toolkit (egui) can draw: its own fonts (Ubuntu Light, and Hack,
for which Liberation Mono stands in here), flat fills, rounded rectangles, circles, arcs, cubic
curves and bars. Colours from the icon: jade #1BA572, ivory #EFE9DC, ink #0B0B0C.

The overview is a map of who is using what: the AI assistants on the left, the hub (the octopus)
in the middle, the apps in use on the right, one line per chat in its assistant's colour. Thick
lines are working, thin ones idle, dashed ones broken. The apps not in use wait below.

Pages: 1 the overview, light and dark; 2 every window size; 3 the Details tab; 4 every state of
the overview; 5 its menus; 6 its windows, every state of each.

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



# ---------------------------------------------------------------- the windows

def vector(name, path, color, weight=1.6, fill="none", w=None, h=None):
    node = {"type": "vector", "name": name, "path": path,
            "props": {"fill": fill, "stroke": color if fill == "none" else "none", "strokeWeight": weight, "strokeCap": "round", "strokeJoin": "round"}}
    if w:
        node.update(width=w, height=h)
    return node


class Dialog:
    """A window over the panel. One shape for all of them: a mark that says how it went, the title
    in words and what to do in a line; what it lists on a surface of its own, a line that failed
    tinted with its fix; one coloured button, for the thing to do (jade does it, red removes),
    plain ones to cancel or close; links in jade words. No outlines, but a radio's ring and the
    drop zone's dashes."""

    def __init__(self, key, width=540):
        self.P, self.key, self.W = PALETTES[key], key, width
        self.narrow = width < 500
        self.pad = 18 if self.narrow else 24

    # -------------------------------------------------------- pieces

    def button(self, label, look, disabled=False, small=False):
        P = self.P
        plain = P["button"] if self.key == "light" else "#3A3935"
        fill, color = {"primary": (P["primary"], P["primary_text"]), "danger": (P["red"], IVORY), "plain": (plain, P["button_text"]),
                       "wash": (P["wash"], P["wash_text"])}[look]
        extra = {"opacity": 0.4} if disabled else {}
        h, side, size = (26, 11, 12.5) if small else (32, 16, 13.5)
        return frame(f"Button — {label}", [text(label, size, color)], height=h, padding=[0, side, 0, side], cornerRadius=8, fill=fill, mainAlign="center",
                     crossAlign="center", **extra)

    def mark(self, kind):
        """The round mark at the top: how it went."""
        P = self.P
        inner, fill = {
            "good": (check_mark(P["on_text"], 15), P["wash"]),
            "problem": (text("!", 20, P["red_text"]), P["red_tint"]),
            "notice": (text("!", 20, P["amber_text"]), P["amber_tint"]),
            "working": (spinner(P["on"], 18), P["button"]),
            "off": (dot(P["off"], 12, ring=True), P["tile"]),
        }[kind]
        return frame(f"Mark {kind}", [inner], width=40, height=40, cornerRadius=20, fill=fill, mainAlign="center", crossAlign="center")

    def head(self, mark, title, about=None, closable=True):
        P = self.P
        words = frame("Title", [text(title, 19, P["text"], fill_width=True), text(about, 13, P["text2"], fill_width=True) if about else None],
                      layout="vertical", gap=3, sizingH="fill")
        close = frame("Close", [text("×", 18, P["text2"])], width=28, height=28, cornerRadius=7, mainAlign="center", crossAlign="center") if closable else None
        return frame("Head", [self.mark(mark) if mark else None, words, close], gap=14, crossAlign="center", sizingH="fill")

    def line_mark(self, kind):
        """The mark of a line in a list: done, failed, needs you, skipped, under way, to come, or its number."""
        P = self.P
        if kind.startswith("n"):
            inner = frame("Number", [text(kind[1:], 11.5, P["text"])], width=20, height=20, cornerRadius=10, fill=P["button"], mainAlign="center", crossAlign="center")
        else:
            inner = {
                "done": check_mark(P["on_text"], 12),
                "failed": text("×", 16, P["red_text"]),
                "warned": text("!", 14, P["amber_text"]),
                "skipped": rect("Dash", 9, 1.6, P["off"]),
                "current": spinner(P["on"], 12),
                "waiting": dot(P["caption"], 7, ring=True),
            }[kind]
        return frame("Line mark", [inner], width=20, height=20, mainAlign="center", crossAlign="center")

    def check(self, kind, name, found, fix=None):
        P = self.P
        name_color = P["red_text"] if kind == "failed" else P["text"]
        found_color = {"failed": P["red_text"], "warned": P["amber_text"], "waiting": P["caption"], "current": P["text2"], "skipped": P["text2"]}.get(kind, P["text"])
        cells = [self.line_mark(kind), frame("Name", [text(name, 13.5, name_color)], width=96 if self.narrow else 116), text(found, 13, found_color, fill_width=True)]
        if fix:
            cells.append(self.button(fix, "wash", small=True))
        fill = {"failed": P["red_tint"], "warned": P["amber_tint"]}.get(kind, "none") if fix or kind == "failed" else "none"
        return frame(f"Check {name}", cells, gap=10, height=38, padding=[0, 8, 0, 8], cornerRadius=8, fill=fill, crossAlign="center", sizingH="fill")

    def step(self, kind, words, color=None):
        P = self.P
        return frame(f"Step {words[:24]}", [self.line_mark(kind), text(words, 13.5, color or (P["caption"] if kind == "waiting" else P["text"]), fill_width=True)],
                     gap=10, padding=[8, 8, 8, 8], crossAlign="center", sizingH="fill")

    def group(self, rows, name="Group"):
        return frame(name, rows, layout="vertical", gap=2, padding=[6, 6, 6, 6], cornerRadius=12, fill=self.P["tile"], sizingH="fill")

    def para(self, words, color=None, size=13.5):
        return text(words, size, color or self.P["text"], fill_width=True)

    def link(self, words, disabled=False):
        return text(words, 13.5, self.P["caption"] if disabled else self.P["on_text"], name=f"Link {words}")

    def foot(self, left=None, buttons=()):
        """The last line: a link or a note at the left, the buttons at the right; the coloured one last."""
        items = [left, spacer()] + list(buttons) if left else [spacer()] + list(buttons)
        if self.narrow and left and len(buttons) > 1:
            return frame("Foot", [left, frame("Buttons", [spacer()] + list(buttons), gap=8, sizingH="fill")], layout="vertical", gap=12, sizingH="fill")
        return frame("Foot", items, gap=8, crossAlign="center", sizingH="fill")

    def radio(self, on):
        P = self.P
        return frame("Radio", [dot(P["on"], 8)] if on else [], width=18, height=18, cornerRadius=9, stroke=P["on"] if on else P["caption"], strokeWeight=1.5,
                     strokeAlign="inside", mainAlign="center", crossAlign="center")

    def choice(self, on, title, aside=None, note=None, note_color=None, inside=()):
        P = self.P
        head = frame("Choice title", [text(title, 14.5, P["text"]), text(aside, 12.5, P["text2"]) if aside else None], gap=8, crossAlign="center")
        body = [head, text(note, 12.5, note_color or P["text2"], fill_width=True) if note else None] + list(inside)
        return frame(f"Choice {title}", [self.radio(on), frame("Choice body", body, layout="vertical", gap=8, sizingH="fill")], gap=12,
                     padding=[14, 16, 14, 14], cornerRadius=12, fill=P["wash"] if on else P["tile"], sizingH="fill")

    def folder(self, path, saving=None, removable=True):
        P = self.P
        cells = [text(path, 12.5, P["text"], mono=True), spacer()]
        if saving is True:
            cells.append(text("saves here", 12, P["on_text"]))
        elif saving is False:
            cells.append(text("Save here", 12, P["text2"]))
        if removable:
            cells.append(frame("Take it away", [text("×", 15, P["text2"])], width=22, height=22, cornerRadius=6, mainAlign="center", crossAlign="center"))
        return frame(f"Folder {path}", cells, gap=10, height=34, padding=[0, 6, 0, 12], cornerRadius=8, fill=P["popup"], crossAlign="center", sizingH="fill")

    def drop_zone(self, hovering=False):
        P = self.P
        arrow = vector("Arrow", "M 8 0 L 8 16 M 2 10 L 8 16 L 14 10", P["on"] if hovering else P["text2"], 1.6)
        body = [arrow, text("Drop the app's command-line tool here", 14, P["text"]), self.button("or choose the file…", "plain", small=True)]
        return frame("Drop zone", body, layout="vertical", gap=12, height=150, sizingH="fill", cornerRadius=12, fill=P["wash"] if hovering else P["tile"],
                     stroke=P["on"] if hovering else P["caption"], strokeWeight=1.2, strokeAlign="inside", dashes=[6, 5], mainAlign="center", crossAlign="center")

    def chosen(self, state):
        P = self.P
        mark = {"yes": frame("Mark", [check_mark(P["on_text"], 12)], width=30, height=30, cornerRadius=15, fill=P["wash"], mainAlign="center", crossAlign="center"),
                "no": frame("Mark", [text("×", 16, P["red_text"])], width=30, height=30, cornerRadius=15, fill=P["red_tint"], mainAlign="center", crossAlign="center"),
                "checking": frame("Mark", [spinner(P["on"], 14)], width=30, height=30, cornerRadius=15, fill=P["button"], mainAlign="center", crossAlign="center")}[state]
        line, color = {"yes": ("It has an mcp command, so the hub can run it.", P["on_text"]),
                       "no": ("Its help lists no mcp command: it isn't an app's command-line tool.", P["red_text"]),
                       "checking": ("Looking at what it can do…", P["text2"])}[state]
        body = [text("chromaforge-cli.exe", 14, P["text"], mono=True), text(line, 12.5, color, fill_width=True), text(r"C:\Tools\Chromaforge", 11.5, P["caption"], mono=True)]
        return frame("Chosen file", [mark, frame("Chosen file words", body, layout="vertical", gap=3, sizingH="fill"), self.button("Change…", "plain", small=True)], gap=12,
                     padding=[14, 14, 14, 14], cornerRadius=12, fill=P["tile"], crossAlign="center", sizingH="fill")

    def field(self, label, value, mono=False, hint=None, hint_color=None, placeholder=False, menu=False):
        P = self.P
        cells = [text(value, 13.5, P["caption"] if placeholder else P["text"], mono=mono), spacer() if menu else None,
                 vector("Fold", "M 0 0 L 8 0 L 4 5 Z", P["text2"], fill=P["text2"]) if menu else None]
        box = frame(f"Field {label}", cells, height=36, padding=[0, 12, 0, 12], cornerRadius=8, fill=P["tile"], crossAlign="center", sizingH="fill")
        return frame(f"Labelled {label}", [text(label, 12, P["text2"]), box, text(hint, 11.5, hint_color or P["caption"], fill_width=True) if hint else None],
                     layout="vertical", gap=5, sizingH="fill")

    def fields(self, *fields):
        return frame("Fields", list(fields), layout="vertical" if self.narrow else "horizontal", gap=12, sizingH="fill")

    def fold(self, open_, heading, about):
        P = self.P
        tri = vector("Fold", "M 0 0 L 8 0 L 4 6 Z" if open_ else "M 0 0 L 6 4 L 0 8 Z", P["text"], fill=P["text"])
        return frame("Fold", [tri, text(heading, 13.5, P["text"]), text(about, 12, P["caption"]) if not self.narrow else None], gap=8, crossAlign="center")

    def report(self):
        P = self.P
        lines = ("DIAGNOSIS  VectorCraft  ·  2026-12-06 21:40\n\n[OK]  Program   vectorcraft-cli 0.24.1\n[OK]  Files     only C:\\Users\\Public\\Documents\n"
                 "[XX]  Port 7802 used by another program (svchost.exe, pid 4120)\n[--]  Server    not running: it can't start on a busy port")
        return frame("Unfolded report", [text(lines, 11.5, P["text"], mono=True)], padding=[12, 14, 12, 14], cornerRadius=10, fill=P["window"], sizingH="fill")

    def leftover(self, words, path):
        P = self.P
        body = frame("Left over words", [text(words, 13, P["text"], fill_width=True), text(path, 12, P["text"], mono=True)], layout="vertical", gap=6, sizingH="fill")
        return frame("Left over", [self.line_mark("warned"), body], gap=10, padding=[12, 14, 12, 12], cornerRadius=12, fill=P["amber_tint"], sizingH="fill")

    def window(self, name, children):
        P = self.P
        return frame(f"Dialog {name}", children, layout="vertical", width=self.W, gap=16, padding=[self.pad] * 4, cornerRadius=14, fill=P["popup"],
                     effects=[{"type": "dropShadow", "color": P["shadow"], "offset": [0, 12], "radius": 32}])

    # -------------------------------------------------------- Diagnose

    def diagnose(self, state):
        h, c = self.head, self.check
        if state == "checking":
            rows = [c("done", "Program", "photocraft-cli 0.23.1"), c("done", "Files", r"only C:\Users\Public\Pictures"), c("current", "Server", "checking…"),
                    c("waiting", "Engine", "waiting"), c("waiting", "Claude Code", "waiting"), c("waiting", "Codex", "waiting")]
            return [h("working", "Checking PhotoCraft…", "This takes a few seconds."), self.group(rows),
                    self.foot(self.link("Show the full report", disabled=True), [self.button("Copy report", "plain", disabled=True), self.button("Check again", "plain", disabled=True)])]
        if state in ("problem", "report"):
            rows = [c("done", "Program", "vectorcraft-cli 0.24.1"), c("done", "Files", r"only C:\Users\Public\Documents"),
                    c("failed", "Port 7802", "used by another program", fix="Use port 7812"), c("skipped", "Server", "not running: it can't start on a busy port"),
                    c("done", "Claude Code", "has it"), c("done", "Codex", "has it")]
            out = [h("problem", "VectorCraft doesn't answer", "One thing to fix."), self.group(rows),
                   self.para("Move VectorCraft to a free port and it starts by itself. AI sessions that were open while it wasn't working need to be restarted to reconnect.")]
            if state == "report":
                out.append(self.report())
            out.append(self.foot(self.link("Hide the full report" if state == "report" else "Show the full report"),
                                 [self.button("Copy report", "plain"), self.button("Check again", "plain")]))
            return out
        if state == "client":
            rows = [c("done", "Program", "wordcraft-cli 0.20.1"), c("done", "Files", r"any file on C:\ "), c("done", "Server", "running on port 7806, for 2 hours"),
                    c("done", "Engine", "ready, with 31 tools"), c("done", "Claude Code", "has it"), c("warned", "Codex", "doesn't have it", fix="Add it")]
            return [h("notice", "WordCraft is missing from an AI client", "One thing to fix."), self.group(rows), self.para("Add it to every AI client that is on."),
                    self.foot(self.link("Show the full report"), [self.button("Copy report", "plain"), self.button("Check again", "plain")])]
        if state == "missing":
            rows = [c("failed", "Program", "not found on this computer"), c("skipped", "Files", "—"), c("skipped", "Server", "not running"),
                    c("done", "Claude Code", "has it"), c("done", "Codex", "has it")]
            return [h("problem", "PdfCraft can't be found", "One thing to fix."), self.group(rows), self.para("Install or update PdfCraft with the ArtCraft launcher."),
                    self.foot(self.link("Show the full report"), [self.button("Copy report", "plain"), self.button("Check again", "plain")])]
        if state == "good":
            rows = [c("done", "Program", "photocraft-cli 0.23.1"), c("done", "Files", r"only C:\Users\Public\Pictures"), c("done", "Server", "running on port 7801, for 2 hours"),
                    c("done", "Engine", "ready, with 24 tools"), c("done", "Claude Code", "has it"), c("done", "Codex", "has it")]
            return [h("good", "PhotoCraft is working", "AI sessions you open now connect to it."), self.group(rows),
                    self.foot(self.link("Show the full report"), [self.button("Copy report", "plain"), self.button("Close", "plain")])]
        if state == "off":
            rows = [c("done", "Program", "lightcraft-cli 0.12.0"), c("done", "Files", "any file you can open"), c("skipped", "Server", "not running: it's off"),
                    c("skipped", "Claude Code", "doesn't have it: it's off"), c("skipped", "Codex", "doesn't have it: it's off")]
            return [h("off", "LightCraft is off", "Turn it on to use it in your AI clients."), self.group(rows),
                    self.foot(self.link("Show the full report"), [self.button("Close", "plain"), self.button("Turn on", "primary")])]

    # -------------------------------------------------------- files it may use

    def files(self, state):
        P = self.P
        head = self.head(None, "Files PhotoCraft may use" if state != "one" else "Files WordCraft may use", "AI clients can open and save files only where you allow it.")
        warn = lambda name: f"An AI client could open or overwrite any of your files with {name}."
        add = frame("Add", [self.link("+ Add a folder…"), text("or drop one on this window", 12, P["caption"])], gap=10, crossAlign="center")
        if state == "folders":
            only = self.choice(True, "Only these folders", "and everything in them",
                               inside=[self.folder(r"C:\Users\Public\Pictures", saving=False), self.folder(r"D:\Photos\Edits", saving=True), add])
            body = [self.choice(False, "Any file I can open", note=warn("PhotoCraft"), note_color=P["amber_text"]), only]
            foot = self.foot(text("PhotoCraft restarts to apply it.", 12.5, P["text2"]), [self.button("Cancel", "plain"), self.button("Save", "primary")])
        elif state == "any":
            inside = [text("PhotoCraft saves into one folder only:", 12.5, P["text2"]), self.folder(r"D:\Photos\Edits", removable=False),
                      frame("Choose", [self.button("Choose another folder…", "plain", small=True)])]
            body = [self.choice(True, "Any file I can open", note=warn("PhotoCraft"), note_color=P["amber_text"], inside=inside),
                    self.choice(False, "Only these folders", "and everything in them")]
            foot = self.foot(text("PhotoCraft restarts to apply it.", 12.5, P["text2"]), [self.button("Cancel", "plain"), self.button("Save", "primary")])
        elif state == "one":
            inside = [text("WordCraft takes one folder only, so it is given this drive:", 12.5, P["text2"]), self.folder("C:\\", removable=False)]
            body = [self.choice(True, "Any file I can open", note=warn("WordCraft"), note_color=P["amber_text"], inside=inside),
                    self.choice(False, "Only this folder", "and everything in it")]
            foot = self.foot(None, [self.button("Cancel", "plain"), self.button("Save", "primary")])
        else:  # none yet
            only = self.choice(True, "Only these folders", "and everything in them", inside=[text("No folder yet: add the first one.", 12.5, P["text2"]), add])
            body = [self.choice(False, "Any file I can open", note=warn("PhotoCraft"), note_color=P["amber_text"]), only]
            foot = self.foot(text("PhotoCraft restarts to apply it.", 12.5, P["text2"]), [self.button("Cancel", "plain"), self.button("Save", "primary", disabled=True)])
        return [head] + body + [foot]

    # -------------------------------------------------------- a custom app

    def custom(self, state):
        P = self.P
        head = self.head(None, "Add a custom app", "A fork or your own build of an ArtCraft app.")
        names = lambda id_, hint=None, color=None: self.fields(self.field("Name", "Chromaforge"),
                                                              self.field("Name the AI clients see", id_, mono=True, hint=hint or "lowercase letters, numbers and dashes", hint_color=color))
        more = self.fold(False, "More options", "how to start it, where it lists recent libraries")
        if state in ("start", "hover"):
            body = [self.drop_zone(state == "hover"), text("It's the file whose name ends in -cli, next to the app's main program.", 12.5, P["text2"], fill_width=True)]
            ready = False
        elif state == "checking":
            body = [self.chosen("checking")]
            ready = False
        elif state == "yes":
            body = [self.chosen("yes"), names("chromaforge"), more]
            ready = True
        elif state == "no":
            body = [self.chosen("no"), names("chromaforge"), more]
            ready = False
        else:  # a name that won't do, more options open
            options = frame("Options", [self.field("Start it like", "work it out from its --help", menu=True),
                                        self.field("Settings folder", "where a photo app lists its recent libraries", placeholder=True)],
                            layout="vertical", gap=12, sizingH="fill")
            body = [self.chosen("yes"), names("Chroma Forge", "lowercase letters, numbers and dashes: no capitals or spaces", P["red_text"]),
                    self.fold(True, "More options", "how to start it, where it lists recent libraries"), options]
            ready = False
        return [head] + body + [self.foot(None, [self.button("Cancel", "plain"), self.button("Add and turn on", "primary", disabled=not ready)])]

    # -------------------------------------------------------- something went wrong

    def failure(self, state):
        if state == "fix":
            return [self.head("problem", "PhotoCraft couldn't turn on"),
                    self.para("Port 7801 is already used by another program, so its server can't start there. Port 7811 is free."),
                    self.foot(self.link("Diagnose"), [self.button("Close", "plain"), self.button("Use port 7811 and turn on", "primary")])]
        return [self.head("problem", "Codex couldn't be given the apps"),
                self.para(r"~\.codex\config.toml can't be read: expected `=` at line 12. Fix it, or move it away: nothing in it was changed."),
                self.foot(None, [self.button("Close", "plain")])]

    # -------------------------------------------------------- uninstall

    def uninstall(self, state):
        P = self.P
        stays = self.step("done", "Your ArtCraft apps and their files stay as they are.")
        if state == "confirm":
            steps = [self.step("n1", "Turn off your 4 apps and take them out of Claude Code, Claude Desktop and Codex"),
                     self.step("n2", "Delete the Craft MCP Hub app and its programs"), self.step("n3", "Delete its settings, logs and downloaded tools")]
            return [self.head("notice", "Uninstall Craft MCP Hub?", "Here is what happens:"), self.group(steps), stays,
                    self.foot(text("Open AI sessions lose these servers.", 12.5, P["text2"]), [self.button("Cancel", "plain"), self.button("Uninstall", "danger")])]
        if state == "nothing":
            return [self.head("off", "Uninstall Craft MCP Hub?"), self.para("There is nothing to remove: the hub isn't set up on this computer."),
                    self.foot(None, [self.button("Close", "plain")])]
        if state == "working":
            steps = [self.step("done", "Turned off your 4 apps and took them out of your AI clients"), self.step("current", "Deleting the app and its programs…"),
                     self.step("waiting", "Delete its settings, logs and downloaded tools")]
            return [self.head("working", "Uninstalling Craft MCP Hub…", "This takes a few seconds.", closable=False), self.group(steps),
                    text("Keep this window open until it's done.", 12.5, P["text2"])]
        steps = [self.step("done", "Turned off your 4 apps and took them out of your AI clients"), self.step("done", "Deleted the app and its programs"),
                 self.step("done", "Deleted its settings, logs and downloaded tools")]
        return [self.head("good", "Craft MCP Hub is uninstalled", "Thanks for trying it."), self.group(steps),
                self.leftover("Delete this folder once this window is closed, and take it out of your PATH (Settings › Edit environment variables for your account):",
                              r"C:\Users\You\.crafthub\bin"),
                self.step("done", "Your ArtCraft apps are still here."), self.foot(None, [self.button("Close", "plain")])]


WINDOWS = [
    ("Diagnose", 580, [("Checking: each step as it comes", "diagnose", "checking"), ("A problem, with its fix in its line", "diagnose", "problem"),
                       ("The full report, unfolded", "diagnose", "report"), ("Missing from an AI client: amber, as on its card", "diagnose", "client"),
                       ("The app isn't on this computer", "diagnose", "missing"), ("All well", "diagnose", "good"), ("An app that is off: Turn on is the thing to do", "diagnose", "off")]),
    ("Files it may use", 540, [("Only these folders, the one it saves into marked", "files", "folders"), ("Any file, for an app that saves into one folder", "files", "any"),
                               ("Any file, for an app that takes one folder only", "files", "one"), ("Only these folders, none yet: nothing to save", "files", "none")]),
    ("A custom app", 540, [("To start: drop the tool or choose it", "custom", "start"), ("A file over the window", "custom", "hover"), ("Looking at the file", "custom", "checking"),
                           ("A tool it can run, names filled in", "custom", "yes"), ("A file that isn't an app's tool", "custom", "no"),
                           ("A name the clients can't take, more options open", "custom", "name")]),
    ("Something went wrong", 500, [("With its fix", "failure", "fix"), ("Without one: Close", "failure", "plain")]),
    ("Uninstall", 540, [("What it will do, asked first", "uninstall", "confirm"), ("Nothing to remove", "uninstall", "nothing"), ("Under way", "uninstall", "working"),
                        ("Done, with what is left to do by hand", "uninstall", "done")]),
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
script += [
    {"command": "page.add", "params": {"name": "6 · Windows"}},
    {"command": "page.setBackground", "params": {"color": "#3A3B39"}},
    label("The windows, one shape for all: a mark says how it went, the title says it in words, a line says what to do.", 0, -130, 26),
    label("What a window lists sits on a surface of its own; a line that failed is tinted, with its fix in it. One coloured button: jade does it, red removes; Cancel and Close stay plain.", 0, -86, 16, NOTE),
    label("Links are jade words, as in the panel. No outlines but a radio's ring and the drop zone's dashes. A window wider or taller than the panel's own fits in it and scrolls.", 0, -60, 16, NOTE),
]
y = 0
ROW_HEIGHT = {"Diagnose": 780, "Files it may use": 660, "A custom app": 640, "Something went wrong": 360, "Uninstall": 620}
for title, width, states in WINDOWS:
    script.append(label(title, 0, y, 24))
    for i, (what, kind, state) in enumerate(states):
        x = i * (width + 80)
        d = Dialog("light", width)
        script.append(label(f"{chr(97 + i)} · {what}", x, y + 44, 15, NOTE))
        script.append({"command": "node.create", "params": dict(x=x, y=y + 74, **d.window(f"{title} {chr(97 + i)}", getattr(d, kind)(state)))})
    y += ROW_HEIGHT[title]
script.append(label("In the narrowest window, 480 wide: the window takes the width it has; fields, and a link with two buttons, go under each other", 0, y, 24))
for i, (what, kind, state) in enumerate([("Diagnose", "diagnose", "problem"), ("Files it may use", "files", "folders"), ("A custom app", "custom", "name"),
                                         ("Uninstall", "uninstall", "confirm")]):
    x = i * (480 + 80)
    script.append(label(what, x, y + 44, 15, NOTE))
    script.append({"command": "node.create", "params": {"type": "rectangle", "name": "The panel's window, 480 wide", "x": x, "y": y + 74, "width": 480, "height": 860,
                                                        "props": {"fill": "#262725", "cornerRadius": 12}}})
    d = Dialog("light", 456)
    script.append({"command": "node.create", "params": dict(x=x + 12, y=y + 104, **d.window(f"Narrow {chr(97 + i)}", getattr(d, kind)(state)))})
y += 1000
script.append(label("Dark", 0, y, 24))
x = 0
for i, (what, kind, state, width) in enumerate([("Diagnose, a problem", "diagnose", "problem", 580), ("Files it may use, any file", "files", "any", 540),
                                                ("A custom app", "custom", "yes", 540), ("Uninstalled", "uninstall", "done", 540)]):
    script.append(label(what, x, y + 44, 15, NOTE))
    d = Dialog("dark", width)
    script.append({"command": "node.create", "params": dict(x=x, y=y + 74, **d.window(f"Dark {chr(97 + i)}", getattr(d, kind)(state)))})
    x += width + 80
y += 780
script += rehug("six", ("Dialog ", "Group", "Choice ", "Chosen file", "Fields", "Labelled ", "Foot", "Head", "Title", "Step ", "Left over", "Options", "Unfolded report"))
script.append(margin(y))
script.append({"command": "page.select", "params": {"index": 0}})

json.dump(script, open(sys.argv[1], "w", encoding="utf-8"), ensure_ascii=False)
print("steps:", len(script))
