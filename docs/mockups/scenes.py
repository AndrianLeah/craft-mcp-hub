"""Takes the scenes of the moving sketch, landing-motion.html, as drawings for the mockup.

    python docs/mockups/scenes.py <work folder>

It opens the sketch in Chrome, without a window and with reduced motion, so every scene is in its
finished pose, and has it draw each one on a canvas that writes down the paths instead of painting
them. In <work folder>/scenes it leaves an SVG of each, and layout.json: where the sheet, the tool's tag
and the page's parts are.
"""

import asyncio
import json
import subprocess
import sys
import urllib.request
from pathlib import Path

import websockets

HERE = Path(__file__).resolve().parent
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
WORK = Path(sys.argv[1]).resolve() / "scenes"

PEN = r"""
class Pen { // a canvas that writes an SVG
  constructor() { this.out = [[]]; this.marks = {}; this.stack = []; this.m = [1, 0, 0, 1, 0, 0]; this.s = { fillStyle: "#000", strokeStyle: "#000", lineWidth: 1, lineCap: "butt", globalAlpha: 1, font: "", textBaseline: "" }; this.path = []; this.real = document.createElement("canvas").getContext("2d");
    for (const k of Object.keys(this.s)) Object.defineProperty(this, k, { get: () => this.s[k], set: v => { this.s[k] = v; } }); }
  save() { this.stack.push([this.m.slice(), { ...this.s }]); } restore() { [this.m, this.s] = this.stack.pop(); }
  by(n) { const m = this.m; this.m = [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]]; }
  translate(x, y) { this.by([1, 0, 0, 1, x, y]); } scale(x, y) { this.by([x, 0, 0, y, 0, 0]); } rotate(a) { this.by([Math.cos(a), Math.sin(a), -Math.sin(a), Math.cos(a), 0, 0]); }
  at(x, y) { const m = this.m; return `${+(m[0] * x + m[2] * y + m[4]).toFixed(1)} ${+(m[1] * x + m[3] * y + m[5]).toFixed(1)}`; }
  beginPath() { this.path = []; } moveTo(x, y) { this.path.push("M" + this.at(x, y)); } lineTo(x, y) { this.path.push("L" + this.at(x, y)); } closePath() { this.path.push("Z"); }
  quadraticCurveTo(a, b, x, y) { this.path.push(`Q${this.at(a, b)} ${this.at(x, y)}`); }
  ellipse(x, y, rx, ry, turn, a, b, back) {
    let sweep = b - a; if (back && sweep > 0) sweep -= TAU; if (!back && sweep < 0) sweep += TAU; const n = Math.max(1, Math.ceil(Math.abs(sweep) / (Math.PI / 2) - 1e-6)), d = sweep / n, k = 4 / 3 * Math.tan(d / 4);
    const p = (u, v) => this.at(x + u * rx, y + v * ry); this.path.push((this.path.length && this.path[this.path.length - 1] !== "Z" ? "L" : "M") + p(Math.cos(a), Math.sin(a)));
    for (let i = 0; i < n; i++) { const s = a + d * i, e = s + d; this.path.push(`C${p(Math.cos(s) - k * Math.sin(s), Math.sin(s) + k * Math.cos(s))} ${p(Math.cos(e) + k * Math.sin(e), Math.sin(e) - k * Math.cos(e))} ${p(Math.cos(e), Math.sin(e))}`); }
    if (Math.abs(sweep) > TAU - 1e-6) this.path.push("Z");
  }
  arc(x, y, r, a, b, back) { this.ellipse(x, y, r, r, 0, a, b, back); }
  roundRect(x, y, w, h, r) { const q = Math.PI / 2; for (const [cx, cy, a] of [[x + w - r, y + r, -q], [x + w - r, y + h - r, 0], [x + r, y + h - r, q], [x + r, y + r, 2 * q]]) { if (a === -q) this.moveTo(cx, cy - r); this.ellipse(cx, cy, r, r, 0, a, a + q); } this.closePath(); }
  put(x) { this.out[this.out.length - 1].push(x); } see() { return this.s.globalAlpha < 1 ? ` opacity="${this.s.globalAlpha.toFixed(2)}"` : ""; }
  fill() { this.put(`<path d="${this.path.join("")}" fill="${this.s.fillStyle}"${this.see()}/>`); }
  stroke() { this.put(`<path d="${this.path.join("")}" fill="none" stroke="${this.s.strokeStyle}" stroke-width="${(this.s.lineWidth * Math.hypot(this.m[0], this.m[1])).toFixed(2)}" stroke-linecap="${this.s.lineCap}"${this.see()}/>`); }
  clearRect() {} setTransform() {}
  measureText(t) { this.real.font = this.s.font; return this.real.measureText(t); }
  fillText(text, x, y) { const [px, py] = this.at(x, y).split(" ").map(Number); this.marks.tag = { text, x: px, y: py, size: parseFloat(this.s.font.split(" ")[1]) }; }
  drawImage(pic, ...a) {
    if (a.length === 8) { this.marks.sheet = { m: this.m }; this.out[this.out.length - 1].splice(-2); this.out.push([]); return; } // the sheet is a component of the mockup
    const name = pic === surface.head ? "head" : Object.keys(ART).find(k => ART[k] === pic.src), svg = atob(ART[name].split(",")[1]), box = svg.match(/viewBox="([^"]+)"/)[1].split(" ").map(Number);
    this.save(); this.translate(a[0], a[1]); this.scale(a[2] / box[2], a[3] / box[3]); this.translate(-box[0], -box[1]);
    const outer = svg.match(/<svg[^>]*>/)[0], kept = [...outer.matchAll(/(stroke[\w-]*|fill)="[^"]*"/g)].map(x => x[0]).join(" ");
    this.put(`<g transform="matrix(${this.m.map(v => +v.toFixed(5)).join(" ")})" ${kept}>${decodeURIComponent(escape(svg)).replace(/<svg[^>]*>|<\/svg>|<title>.*?<\/title>/g, "")}</g>`); this.restore();
  }
}
const taken = scene => { const p = new Pen(); scene.draw(p); return { w: scene.W, h: scene.H, parts: p.out.map(o => o.join("\n")), ...p.marks }; };
const lines = el => { // the text, broken where the page breaks it
  const t = el.firstChild, r = document.createRange(); let last = null, said = "";
  for (const m of t.data.matchAll(/\S+/g)) { r.setStart(t, m.index); r.setEnd(t, m.index + 1); const y = r.getBoundingClientRect().top; said += (last === null ? "" : y > last + 4 ? "\n" : " ") + m[0]; last = y; } return said; };
const place = (q, section) => { const o = document.querySelector(section).getBoundingClientRect(); return [...document.querySelectorAll(`${section} :is(${q})`)].map(e => { const r = e.getBoundingClientRect(); return [r.left - o.left, r.top - o.top, r.width, r.height].map(v => +v.toFixed(1)); }); };
"""

# name: (width, height, scale, touch)
SIZES = {"wide": (1440, 900, 1, False), "phone": (390, 844, 2, True)}
# What to take there: (theme, name's end, what to do first). Those with a name's end are the hero's other states, wide and in English.
SHOTS = [("night", "", ""), ("light", "", ""), *(("night", f"-{i + 1}", f"surface.ask({i});") for i in (1, 2, 3)),
         ("night", "-asleep", "asleep = true;"), ("night", "-empty", "asleep = true; for (const a of [surface.tool, surface.sheet]) a.deep.v = a.deep.to = 1200;")]


async def take(size, port, folder):
    w, h, scale, touch = SIZES[size]
    chrome = subprocess.Popen([CHROME, "--headless=new", "--hide-scrollbars", f"--remote-debugging-port={port}", f"--user-data-dir={folder}", f"--window-size={w},{h}", "about:blank"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(80):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json"))
                break
            except OSError:
                await asyncio.sleep(0.1)
        url = next(tab["webSocketDebuggerUrl"] for tab in tabs if tab["type"] == "page")
        found, n = {}, 0
        async with websockets.connect(url, max_size=None) as line:
            async def send(method, **params):
                nonlocal n
                n += 1
                me = n
                await line.send(json.dumps({"id": me, "method": method, "params": params}))
                while True:
                    answer = json.loads(await line.recv())
                    if answer.get("id") == me:
                        return answer.get("result", answer)

            async def js(code):
                answer = await send("Runtime.evaluate", expression=code, returnByValue=True, awaitPromise=True)
                if "exceptionDetails" in answer:
                    raise RuntimeError(answer["exceptionDetails"]["exception"]["description"][:600])
                return answer["result"].get("value")

            await send("Page.enable")
            await send("Emulation.setDeviceMetricsOverride", width=w, height=h, deviceScaleFactor=scale, mobile=touch)
            await send("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
            await send("Page.navigate", url=(HERE / "landing-motion.html").as_uri())
            await asyncio.sleep(1.2)
            await js("document.fonts.ready.then(() => 1)")
            await js(PEN + "1")
            for lang in await js("Object.keys(WORDS)"):
                await js(f"asleep = false; say('{lang}'); surface.ask(0); deep.hold(deep.cells.find(b => b.innerText.startsWith('PhotoCraft'))); scenes.forEach(s => s.size()); 1")
                where = await js("""({over: document.documentElement.scrollWidth - innerWidth, hero: place('.words > *, .chips, .talk, .talk > div, #sleep', '.hero'), sea: document.querySelector('.sea').offsetTop,
                    apps: place('.head > *, .apps button', '.deep'), who: place('.who > *', '.deep'), steps: place('h2, li b, h3, li p', '.steps'),
                    lines: Object.fromEntries(['title', 'apps', 'who', 'steps'].map(w => [w, lines(document.querySelector(`[data-w="${w}"]`))]))})""")
                found[f"{size}-{lang}"] = where
                for theme, end, first in SHOTS:
                    if end and (size, lang) != ("wide", "en"):
                        continue
                    name = f"{size}-{lang}-{theme}{end}"
                    await js(f"document.documentElement.dataset.theme = '{theme}'; asleep = false; surface.blink = 0; for (const a of [surface.tool, surface.sheet]) a.deep.v = a.deep.to = 0; surface.ask(0); {first} scenes.forEach(s => s.size()); 1")
                    for scene in ("surface",) if end else ("surface", "deep", "steps"):
                        drawn = await js(f"taken({scene})")
                        for part, paths in zip(("back", "front"), drawn["parts"]):
                            (WORK / f"{name}-{scene}-{part}.svg").write_text(
                                f'<svg xmlns="http://www.w3.org/2000/svg" width="{drawn["w"]:g}" height="{drawn["h"]:g}" viewBox="0 0 {drawn["w"]:g} {drawn["h"]:g}">\n{paths}\n</svg>\n', encoding="utf-8", newline="\n")
                        found[f"{name}-{scene}"] = {k: v for k, v in drawn.items() if k != "parts"}
        return found
    finally:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(chrome.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


async def main():
    WORK.mkdir(parents=True, exist_ok=True)
    found = {}
    for part in await asyncio.gather(*(take(size, 9461 + i, WORK / f"chrome-{size}") for i, size in enumerate(SIZES))):
        found.update(part)
    (WORK / "layout.json").write_text(json.dumps(found, indent=1, ensure_ascii=False), encoding="utf-8")
    print(len(list(WORK.glob("*.svg"))), "drawings,", sum(f.stat().st_size for f in WORK.glob("*.svg")) // 1024, "KB")


if __name__ == "__main__":
    asyncio.run(main())
