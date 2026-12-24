// The page's moving scenes, each on a canvas: the octopus at the surface, the arms among the apps, the three ways
// to work, and the arm along the steps. The words say it all without them. With "reduce motion" on, or put to
// sleep, each stands still in its finished pose.
import { Arm, Spring, TAU, clamp, mix } from "./arm.js";

const INK = "#0B0B0C", IVORY = "#EFE9DC", ENGRAVED = { ink: INK, body: IVORY };
const SKIES = {
  dark: { moon: "#1BA572", far: "#0A2A1F", farther: "#0F3D2C" },
  light: { moon: "#CFE6D9", far: "#179463", farther: "#189A68" },
};

// What an arm brings up for each example: the app, its tool (size, where it is held, how it hangs, how it tilts at work).
const TOOLS = [
  { app: "VectorCraft", colour: "#E8573F", w: 120, h: 300, grip: [60, 66], turn: .24, aside: -1.2, size: .8 },
  { app: "PhotoCraft", colour: "#2F7BF5", w: 230, h: 200, grip: [115, 26], turn: .06, aside: -.2, size: .84 },
  { app: "WordCraft", colour: "#3F5FE0", w: 250, h: 230, grip: [125, 66], turn: -.05, aside: -.1, size: .8 },
  { app: "PdfCraft", colour: "#E8204F", w: 190, h: 230, grip: [95, 30], turn: .1, aside: -.5, size: .84 },
];
const SHEET = { w: 360, h: 400, grip: [336, 22], turn: -.06, size: .7 };

const $ = (q, e = document) => e.querySelector(q), $$ = (q, e = document) => [...e.querySelectorAll(q)];
const quiet = matchMedia("(prefers-reduced-motion: reduce)"), beside = matchMedia("(min-width: 1081px)");
const wait = ms => new Promise(done => setTimeout(done, ms));

const pointer = { at: null };
let asleep = false, now = 0, sharpest = 2, isDark = () => true;
const moving = () => !asleep && !quiet.matches;

const picture = (src, then) => { const image = new Image(); image.onload = then; image.src = src; return image; };

// ------------------------------------------------ what the scenes share

const scenes = [];
let running = false, last = 0, slow = 0;

// The clock runs only while a scene in view has something to move.
function wake() {
  if (running) return;
  running = true;
  last = 0;
  requestAnimationFrame(frame);
}

function frame(ms) {
  const awake = scenes.filter(scene => scene.seen && scene.W && scene.alive());
  if (!awake.length) { running = false; return; }
  requestAnimationFrame(frame);
  const gap = last ? ms - last : 16;
  if (last && gap < 11) return; // a fast screen gets every other frame
  last = ms;
  // A computer that can't keep up gets a coarser drawing.
  slow = gap > 28 && gap < 200 ? slow + 1 : Math.max(0, slow - 1);
  if (slow > 45 && sharpest > 1) { sharpest = 1; slow = 0; scenes.forEach(scene => scene.size()); }
  const dt = Math.min(.033, gap / 1000);
  if (moving()) now += dt;
  for (const scene of awake) { scene.step(dt, now); scene.paint(); }
}

class Scene {
  constructor(el) {
    this.el = el;
    this.canvas = $("canvas", el);
    this.c = this.canvas.getContext("2d");
    this.seen = false;
    new IntersectionObserver(all => { this.seen = all.at(-1).isIntersecting; if (this.seen) wake(); }, { rootMargin: "80px" }).observe(el);
    new ResizeObserver(() => { const { width, height } = el.getBoundingClientRect(); if (width !== this.W || height !== this.H) this.size(); }).observe(el);
    scenes.push(this);
  }
  alive() { return moving(); }
  size() {
    const { width, height } = this.el.getBoundingClientRect(), d = this.d = Math.min(sharpest, devicePixelRatio || 1);
    this.W = width;
    this.H = height;
    this.canvas.width = Math.round(width * d);
    this.canvas.height = Math.round(height * d);
    this.build();
    this.settle();
    this.paint();
  }
  settle() { for (let i = 0; i < 90; i++) this.step(1 / 30, now); }
  paint() {
    if (!this.W) return;
    this.c.setTransform(this.d, 0, 0, this.d, 0, 0);
    this.c.clearRect(0, 0, this.W, this.H);
    this.draw(this.c);
  }
  // Where an element is, from the scene's corner.
  place(el) {
    const o = this.el.getBoundingClientRect(), r = el.getBoundingClientRect();
    return { x: r.left - o.left, y: r.top - o.top, w: r.width, h: r.height };
  }
  pointed() {
    const o = this.el.getBoundingClientRect();
    return pointer.at && [pointer.at[0] - o.left, pointer.at[1] - o.top];
  }

  // The grip aims beside where the thing should be, by as much as the curl takes.
  aim(a, x, y) {
    const g = Math.round(a.grip * a.N), h = a.hold();
    a.tx.to = x - (h[0] - a.X[g]);
    a.ty.to = y - (h[1] - a.Y[g]);
  }

  // An arm and what it holds: the thing lies between the arm and its curl.
  held(c, arm, thing, turn, size, draw) {
    const at = arm.hold();
    arm.draw(c, ENGRAVED);
    c.save();
    c.translate(...at);
    c.rotate(turn);
    c.scale(size, size);
    c.translate(-thing.grip[0], -thing.grip[1]);
    draw();
    c.restore();
    arm.draw(c, ENGRAVED, this.front(arm, at, turn, size, thing));
    return at;
  }

  // Where the arm comes round to the front of what it holds: back from its tip, the first place past the thing's edge.
  front(a, at, turn, size, { grip, w, h }) {
    const cos = Math.cos(turn), sin = Math.sin(turn), g = Math.round(a.N * (a.grip - .06));
    const over = i => {
      const dx = a.X[i] - at[0], dy = a.Y[i] - at[1], x = (dx * cos + dy * sin) / size + grip[0], y = (-dx * sin + dy * cos) / size + grip[1], m = a.H[i] / size + 5;
      return x > -m && x < w + m && y > -m && y < h + m;
    };
    let i = a.N;
    while (i > g && !over(i)) i--;
    while (i > g && over(i)) i--;
    return i > g ? i / a.N : a.grip + .1;
  }

  // A name on a tag: an app with its bar, or an assistant with its dot.
  tagWidth(c, name, letter) {
    c.font = `500 ${letter}px Ubuntu, system-ui, sans-serif`;
    return c.measureText(name).width + letter * 2.1;
  }
  tag(c, name, colour, x, y, letter, dot = false) {
    const wide = this.tagWidth(c, name, letter);
    c.fillStyle = IVORY; c.strokeStyle = INK; c.lineWidth = 3;
    c.beginPath(); c.roundRect(x, y, wide, letter * 1.95, 6); c.fill(); c.stroke();
    c.fillStyle = colour;
    c.beginPath();
    if (dot) c.arc(x + letter * .78, y + letter * .98, letter * .3, 0, TAU); else c.roundRect(x + letter * .6, y + letter * .5, 4, letter, 2);
    c.fill();
    c.fillStyle = INK;
    c.textBaseline = "middle";
    c.fillText(name, x + letter * 1.3, y + letter * 1.02);
  }

  // The sea, over all that comes out of it, and the rings around what does.
  drawSea(c, arms, t = now) {
    const { W, H, Wy, u } = this, wave = x => Wy + (5 * Math.sin(x / 52 + t * .8) + 2.6 * Math.sin(x / 21 - t * .55)) * Math.min(1, u * 1.2);
    c.fillStyle = INK;
    c.beginPath();
    c.moveTo(-9, H + 9);
    for (let x = -9; x <= W + 9; x += 8) c.lineTo(x, wave(x));
    c.lineTo(W + 9, H + 9);
    c.fill();
    c.lineCap = "round"; c.strokeStyle = IVORY; c.lineWidth = 2;
    c.beginPath();
    for (let row = 0; row < 3; row++) {
      const gap = 74 + row * 46, down = 9 + row * 13;
      for (let i = -1; i * gap < W + gap; i++) {
        const x = i * gap + i * 37 % 29 + (t * (6 + row * 3) + row * 31) % gap, long = 22 + i * 53 % 23 + row * 8;
        c.moveTo(x, wave(x) + down);
        c.quadraticCurveTo(x + long / 2, wave(x + long / 2) + down + 3, x + long, wave(x + long) + down);
      }
    }
    c.globalAlpha = .55;
    c.stroke();
    for (const a of arms) {
      let i = 0;
      while (i < a.N && a.Y[i] > Wy) i++;
      if (i >= a.N - 2) continue; // all under
      const h = a.H[i] * 1.15;
      for (let ring = 0; ring < 3; ring++) {
        const grown = (ring * 13 + t * 9) % 39;
        c.globalAlpha = 1 - grown / 39;
        c.beginPath();
        c.ellipse(a.X[i], Wy + 6 * u, h + grown * u, (h + grown * u) * .2 + 3, 0, .12, Math.PI - .12);
        c.stroke();
      }
    }
    c.globalAlpha = 1;
  }
}

// ------------------------------------------------ the surface: it comes up with the tool, and with the work done

class Surface extends Scene {
  constructor(el, data) {
    super(el);
    this.asks = data.asks;
    this.empty = !$(".talk", el); // the missing page's: asleep, with nothing to bring
    this.asked = 0; // the example whose tool and work are up
    this.done = 1; // how much of the work is on the sheet
    this.busy = false;
    this.look = [0, 0];
    this.lid = this.empty ? 1 : 0;
    this.headPicture = picture(data.art.head, () => { this.drawHead(); this.paint(); });
    if (!this.empty) { // each is painted as it comes, also when nothing moves
      this.toolPictures = data.art.tools.map(src => picture(src, () => this.paint()));
      this.sheetPictures = data.art.sheets.map(src => picture(src, () => this.paint()));
    }
  }

  build() {
    const { W } = this, wide = beside.matches, u = this.u = wide ? clamp(W / 1440, .74, 1) : clamp(W / 390 * .64, .56, 1); // everything's scale
    const Wy = this.Wy = this.place($(".sea", this.el)).y; // the water
    const cx = this.cx = wide ? W / 2 + Math.min(1280, W - 40) / 2 - 372 * u : W / 2; // the octopus's middle
    const arm = o => new Arm({ ...o, L: o.L * u, root: o.root * u, tip: o.tip * u, x: cx + o.x * u, y: Wy + o.y * u });
    const settled = (a, x, y) => { a.home = [cx + x * u, Wy + y * u]; a.tx.jump(a.home[0]); a.ty.jump(a.home[1]); return a; };
    const before = [this.tool, this.sheet];

    this.far = [
      settled(arm({ x: -300, y: 90, L: 1000, root: 190, tip: 22, curl: 4.4, plain: true, grip: .62, point: -1.35, pace: .28 }), -200, -500),
      settled(arm({ x: 390, y: 120, L: 1080, root: 200, tip: 22, curl: 4.6, side: -1, plain: true, grip: .62, point: -1.8, pace: .25, phase: 2 }), 250, -520),
    ];
    this.tool = settled(arm({ x: wide ? -292 : -226, y: 130, L: 670, root: 108, tip: 6, seed: 11, curl: 5.4, grip: .73, point: -1.65, heading: -1.95, lean: -1.6, free: [-.5, .42], phase: 1, sway: .4 }), wide ? -172 : -150, -268);
    this.sheet = settled(arm({ x: wide ? 352 : 270, y: 290, L: 900, root: 136, tip: 7, side: -1, seed: 4, curl: 5.2, grip: .74, point: -1.5, heading: -1.8, lean: -1, free: [-.5, .34], phase: 3, sway: .4 }), wide ? 322 : 262, -400);
    this.idle = [settled(arm({ x: 60, y: 90, L: 420, root: 84, seed: 21, curl: 4.2, grip: .66, phase: 4, sway: .8 }), 96, -128)];
    // A small one by the words, only where it can't cover them.
    const words = this.place($(".note", this.el) || $(".acts", this.el));
    if (wide && cx - 510 * u > words.x + words.w + 8) this.idle.push(settled(arm({ x: -425, y: 90, L: 360, root: 66, side: -1, seed: 33, curl: 4.6, grip: .66, phase: 5, sway: .8 }), -372, -118));

    [this.tool, this.sheet].forEach((a, i) => {
      a.deep = before[i]?.deep || new Spring(this.empty ? 1200 : moving() ? 700 * u : 0, 34, 10.5); // how far under the water it waits
      a.swing = new Spring(0, 60, 5); // how what it holds swings
      a.stand = a.x;
    });
    this.tool.foot = [new Spring(this.tool.x, 26, 10), new Spring(Wy + 200 * u, 26, 10)];
    this.toolAt = this.tool.home;

    this.drawHead();
  }

  // The head, drawn once at the size it has here.
  drawHead() {
    if (!this.u) return;
    const k = this.k = 1.5 * this.u, head = this.head = document.createElement("canvas"), picture = this.headPicture;
    head.width = 300 * k * this.d;
    head.height = 230 * k * this.d;
    if (picture.complete && picture.naturalWidth) head.getContext("2d").drawImage(picture, 0, 0, head.width, head.height);
  }

  step(dt, t) {
    const { u, cx, Wy, tool, sheet } = this, at = this.pointed();
    for (const a of this.far) { a.ty.to = a.home[1] + Math.sin(t * .3 + a.phase) * 16 * u; a.step(t, dt); }
    for (const a of this.idle) { // these come a little towards the pointer
      let x = a.home[0] + Math.sin(t * .5 + a.phase) * 22 * u, y = a.home[1] + Math.cos(t * .4 + a.phase) * 14 * u;
      if (at) {
        const dx = at[0] - x, dy = at[1] - y, d = Math.hypot(dx, dy) || 1, pull = Math.max(0, 1 - d / 520) * 60 * u;
        x += dx / d * pull;
        y += dy / d * pull;
      }
      a.tx.to = x;
      a.ty.to = Math.min(y, Wy - 40 * u);
      a.step(t, dt);
    }
    if (this.busy) { // the tool goes over the sheet, and the work appears under it
      this.done = Math.min(1, this.done + dt / 1.15);
      const s = sheet.hold();
      this.toolAt = [s[0] + (-296 + Math.sin(t * 17) * 7) * u, s[1] + (-40 + 190 * this.done) * u];
    }
    this.aim(tool, ...this.toolAt);
    this.aim(sheet, sheet.home[0], sheet.home[1] + Math.sin(t * .7) * 5 * u);
    for (const a of [tool, sheet]) {
      a.drop = a.deep.step(dt);
      if (a === tool) {
        a.foot[0].to = a.stand + (this.busy ? 190 * u : 0);
        a.foot[1].to = Wy + (this.busy ? 70 : 200) * u;
        a.x = a.foot[0].step(dt);
        a.y = a.foot[1].step(dt) + a.drop;
      } else a.y = Wy + 290 * u + a.drop;
      a.step(t, dt);
      a.swing.to = (a === tool && this.busy ? TOOLS[this.asked].aside : 0) + clamp(-a.tx.speed * .0011, -.3, .3) + Math.sin(t * .9 + a.phase) * .018;
      a.swing.step(dt);
    }
    // The eye: on what it is making, else on the pointer.
    let to = [Math.sin(t * .4) * .5, 0];
    if (this.busy || this.done < 1) to = [1, -.7];
    else if (at) {
      const dx = at[0] - (cx - 53 * u), dy = at[1] - (Wy - 40 * u), d = Math.max(Math.hypot(dx, dy), 160);
      to = [dx / d, dy / d];
    }
    this.look = this.look.map((v, i) => v + (to[i] - v) * Math.min(1, dt * 7));
    const shut = asleep || this.empty || (moving() && t % 5.3 > 5.12);
    this.lid += ((shut ? 1 : 0) - this.lid) * Math.min(1, dt * 22);
  }

  draw(c) {
    const { Wy, u, cx, k, tool, sheet } = this, sky = SKIES[isDark() ? "dark" : "light"], t = now;
    const disc = (x, y, r) => { c.beginPath(); c.arc(x, y, r * u, 0, TAU); c.fill(); };
    c.fillStyle = sky.farther;
    disc(cx - 560 * u, Wy + 90 * u, 120);
    disc(cx + 480 * u, Wy + 70 * u, 150);
    c.fillStyle = sky.moon;
    disc(cx + 6 * u, Wy - 300 * u, 286);
    for (const a of this.far) a.draw(c, { body: sky.far });
    this.idle[0].draw(c, ENGRAVED);

    const x = cx - 159.6 * k, y = Wy - 219 * k + Math.sin(t * .55) * 5 * u;
    c.drawImage(this.head, x, y, 300 * k, 230 * k);
    this.drawEye(c, x + 115 * k, y + 197.4 * k);
    this.idle[1]?.draw(c, ENGRAVED);

    if (!this.empty) {
      const swing = SHEET.turn + sheet.swing.v;
      this.held(c, sheet, SHEET, swing, SHEET.size * u, () => {
        const picture = this.sheetPictures[this.asked], paper = () => { c.beginPath(); c.roundRect(2, 2, 356, 396, 6); };
        c.fillStyle = IVORY; c.strokeStyle = INK; c.lineWidth = 4;
        paper(); c.fill(); c.stroke();
        if (picture.complete && this.done > 0) c.drawImage(picture, 0, 0, 720, 800 * this.done, 0, 0, 360, 400 * this.done);
        if (this.done < 1) { paper(); c.stroke(); }
      });
      const what = TOOLS[this.asked], turn = what.turn + tool.swing.v, size = what.size * u, at = this.held(c, tool, what, turn, size, () => {
        const picture = this.toolPictures[this.asked];
        if (picture.complete) c.drawImage(picture, 0, 0, what.w, what.h);
      });
      if (!this.busy) this.drawTag(c, what, turn, size, at);
    }
    this.drawSea(c, [...this.idle, ...(this.empty ? [] : [tool, sheet])]);
  }

  drawEye(c, x, y) {
    const open = 1 - this.lid, px = this.look[0] * 5, py = this.look[1] * 4 * open;
    c.save();
    c.translate(x, y);
    c.rotate(-.13);
    c.scale(this.k, this.k);
    c.fillStyle = IVORY;
    c.beginPath(); c.ellipse(0, 0, 18.5, 14, 0, 0, TAU); c.fill();
    c.fillStyle = INK;
    c.beginPath(); c.roundRect(px - 16.5, py - 4.3 * open - .7, 33, 8.6 * open + 1.4, 4.3 * open + .7); c.fill();
    c.restore();
  }

  // The app's name, on a tag under its tool.
  drawTag(c, { app, colour, w, h, grip }, turn, size, at) {
    const { u, W } = this, dx = (w / 2 - grip[0]) * size, dy = (h - grip[1]) * size, letter = Math.max(14, 17 * u), wide = this.tagWidth(c, app, letter);
    const x = clamp(at[0] + dx * Math.cos(turn) - dy * Math.sin(turn) * .55 - wide / 2, 6, W - wide - 6), y = at[1] + dx * Math.sin(turn) + dy * Math.cos(turn) + 14 * u;
    this.tag(c, app, colour, x, y, letter);
  }

  // An example: what it held goes under, the new tool comes up, then the sheet, and the work is done on it.
  async ask(i, aloud) {
    const me = this.turn = {}, gone = () => this.turn !== me, { tool, sheet, u } = this, you = $("#you"), they = $("#they");
    this.begun = true;
    const say = text => {
      they.setAttribute("aria-live", aloud ? "polite" : "off");
      they.textContent = text;
      if (they.parentElement.classList.replace("waiting", "answered") && moving()) they.animate([{ opacity: 0, translate: "0 8px" }, { opacity: 1, translate: "0 0" }], { duration: 350, easing: "ease-out" });
    };
    $$(".chips button", this.el).forEach((button, n) => button.setAttribute("aria-pressed", n === i));
    you.textContent = this.asks[i][0];
    const finish = () => { this.busy = false; this.done = 1; this.toolAt = this.tool.home; say(this.asks[i][1]); };
    this.finish = () => { this.turn = null; this.asked = i; for (const a of [this.tool, this.sheet]) a.deep.jump(0); finish(); };
    if (!moving()) { this.finish(); this.settle(); this.paint(); return; }
    they.setAttribute("aria-live", "off");
    they.textContent = "";
    they.parentElement.className = "waiting";
    this.busy = false;
    this.toolAt = tool.home;
    tool.deep.to = 640 * u;
    sheet.deep.to = 760 * u;
    await wait(780);
    if (gone()) return;
    this.asked = i;
    this.done = 0;
    tool.deep.to = 0;
    await wait(620);
    if (gone()) return;
    sheet.deep.to = 0;
    await wait(1050);
    if (gone()) return;
    this.busy = true;
    await wait(1250);
    if (!gone()) finish();
  }

  // The bubbles are as high as their longest words, so the page below doesn't jump from one example to the next.
  hold() {
    ["#you", "#they"].forEach((q, which) => {
      const p = $(q), said = p.textContent;
      p.style.minHeight = "";
      p.style.minHeight = Math.max(...this.asks.map(ask => { p.textContent = ask[which]; return p.offsetHeight; })) + "px";
      p.textContent = said;
    });
  }
}

// ------------------------------------------------ the deep: an arm reaches for the app you point at

class Deep extends Scene {
  constructor(el) {
    super(el);
    this.cells = $$(".apps li", el);
    this.held = null;
    this.alone = true; // until someone points at an app, it goes and gets one by itself
    this.since = this.turn = 0;
    for (const cell of this.cells) for (const how of ["pointerenter", "click"]) cell.addEventListener(how, () => { this.alone = false; this.hold(cell); });
  }
  hold(cell) {
    if (this.held === cell) return;
    this.held?.classList.remove("held");
    this.held = cell;
    cell.classList.add("held");
    if (!moving()) { this.settle(); this.paint(); }
  }

  build() {
    const { W, H } = this, wide = W > 820;
    this.reachers = [0, 1].map(i => {
      const a = new Arm({ x: i ? W + 50 : -50, y: H * (wide ? .86 : .9), L: W * (wide ? .66 : 1.36), root: wide ? 130 : 78, tip: 6, side: i ? 1 : -1, seed: 50 + i, curl: 4.4, grip: .8, heading: i ? Math.PI + .3 : -.3, point: i ? Math.PI + .1 : -.1, phase: i * 2, pace: .5 });
      const edge = wide ? 26 : 6;
      a.home = [i ? W - edge : edge, H * (wide ? .5 : .55)];
      a.from = [new Spring(a.x, 26, 10), new Spring(a.y, 26, 10)];
      return a;
    });
    this.shadows = [.2, .55, .86].map((x, i) => {
      const a = new Arm({ x: W * x, y: H + 80, L: wide ? 520 : 330, root: wide ? 130 : 84, tip: 12, side: i % 2 ? 1 : -1, curl: 4.4, grip: .64, plain: true, sway: .8, pace: .3, phase: i * 2.2 });
      a.home = [a.x + (i - 1) * 40, H - (wide ? 210 : 130) - i % 2 * 60];
      return a;
    });
    for (const a of [...this.reachers, ...this.shadows]) { a.tx.jump(a.home[0]); a.ty.jump(a.home[1]); }
    // Where each app is taken, and by which arm: the nearer one.
    this.at = new Map(this.cells.map(cell => {
      const r = this.place(cell), right = r.x + r.w / 2 >= W / 2;
      return [cell, { x: r.x + (right ? 2 : -8), y: r.y + 25 + (cell === this.held ? 4 : 0), arm: right ? 1 : 0 }];
    }));
  }

  step(dt, t) {
    if (moving() && this.alone && this.seen) {
      this.since += dt;
      if (this.since > 2.6 || !this.held) { this.since = 0; this.hold(this.cells[[1, 6, 12, 3, 17, 8, 14, 11][this.turn++ % 8] % this.cells.length]); }
    }
    const to = this.at.get(this.held);
    this.reachers.forEach((a, i) => {
      let x = a.home[0] + Math.sin(t * .45 + a.phase) * 24, y = a.home[1] + Math.cos(t * .38 + a.phase) * 30;
      if (to?.arm === i) { const g = Math.round(a.grip * a.N), h = a.hold(); x = to.x - (h[0] - a.X[g]); y = to.y - (h[1] - a.Y[g]); }
      // Its root is out of sight, so it can come in next to what it reaches for.
      const reach = a.grip * a.L * .985;
      a.from[0].to = i ? Math.max(this.W + 40, x + reach) : Math.min(-40, x - reach);
      a.from[1].to = y + (this.W > 820 ? 90 : 60);
      a.x = a.from[0].step(dt);
      a.y = a.from[1].step(dt);
      a.tx.to = x;
      a.ty.to = y;
      a.step(t, dt);
    });
    for (const a of this.shadows) { a.tx.to = a.home[0] + Math.sin(t * .3 + a.phase) * 40; a.ty.to = a.home[1] + Math.cos(t * .26 + a.phase) * 24; a.step(t, dt); }
  }
  draw(c) {
    for (const a of this.shadows) a.draw(c, { body: "#0F1A15" });
    for (const a of this.reachers) a.draw(c, { ink: "#07130E", body: "#17402F", ring: "#22694A" });
  }
}

// ------------------------------------------------ the three ways to work: together, each on its own, on your screen

const NIB = TOOLS[0], WINDOW = { w: 500, h: 372 };

class Way extends Scene {
  constructor(el, kind, data) {
    super(el);
    this.kind = kind; // 0, 1 or 2, as the page lists them
    this.who = data.pair;
    this.you = data.you;
    this.badge = picture(data.art.sheets[0], () => this.paint());
    this.nib = picture(data.art.tools[0], () => this.paint());
  }

  build() {
    const { W, H } = this, u = this.u = clamp(Math.min(W / 400, H / 300), .78, 1.2) * .5; // half the octopus's scale
    this.Wy = H - 104 * u;
    this.cx = W / 2;
    const arm = (x, right, seed, more) => new Arm({
      x: this.cx + x * u, y: this.Wy + 250 * u, L: 880 * u, root: 132 * u, tip: 7 * u, seed, curl: 5.2, grip: .74, phase: seed, sway: .4, free: [-.5, .5],
      ...(right ? { side: -1, point: -1.5, heading: -1.8, lean: -1 } : { side: 1, point: -1.64, heading: -1.34, lean: 1 }), ...more });
    this.arms = [arm(-330, false, 6), arm(330, true, 9)];
    if (this.kind === 2) this.arms = [arm(-330, false, 6, { L: 760 * u })];
    this.pose(now);
    this.points.forEach((p, i) => { const a = this.arms[i]; a.tx.jump(p[0]); a.ty.jump(p[1]); });
  }

  // Where everything is: the sheets or the window, and the points of them that the arms hold.
  pose(t) {
    const { u, cx, Wy, kind } = this, bob = i => Math.sin(t * .7 + i * 2.1) * 5 * u;
    const put = (x, y, turn, size, thing) => {
      const cos = Math.cos(turn) * size * u, sin = Math.sin(turn) * size * u;
      return { turn, size: size * u, x, y, thing, at: ([a, b]) => { const p = a - thing.w / 2, q = b - thing.h / 2; return [x + p * cos - q * sin, y + p * sin + q * cos]; } };
    };
    if (kind === 0) {
      const s = put(cx, Wy - 232 * u + bob(0), Math.sin(t * .5) * .025, .98, SHEET);
      this.things = [s];
      this.grips = [[s, [20, 150]], [s, [340, 60]]];
    } else if (kind === 1) {
      const [a, b] = [put(cx - 176 * u, Wy - 236 * u + bob(0), -.07 + Math.sin(t * .5) * .02, .8, SHEET), put(cx + 176 * u, Wy - 236 * u + bob(1), .07 + Math.sin(t * .45 + 1) * .02, .8, SHEET)];
      this.things = [a, b];
      this.grips = [[a, [24, 30]], [b, [336, 30]]];
    } else {
      const s = put(cx + 26 * u, Wy - 236 * u, 0, 1, WINDOW), big = this.big = .8 + .14 * Math.sin(t * .8);
      this.things = [s];
      this.corner = s.at([285 + 132 * big, 208 + 132 * big]); // the handle you drag
      this.grips = [[s, [150 + Math.sin(t * 1.9) * 26, 96 + Math.sin(t * 2.6) * 18]]];
    }
    this.points = this.grips.map(([s, p]) => s.at(p));
  }

  step(dt, t) {
    this.pose(t);
    this.arms.forEach((a, i) => { this.aim(a, ...this.points[i]); a.step(t, dt); });
  }

  // On something's own scale, from its corner.
  on(c, { x, y, turn, size, thing }, draw) {
    c.save();
    c.translate(x, y);
    c.rotate(turn);
    c.scale(size, size);
    c.translate(-thing.w / 2, -thing.h / 2);
    draw();
    c.restore();
  }
  paper(c, w, h) {
    c.fillStyle = IVORY; c.strokeStyle = INK; c.lineWidth = 5;
    c.beginPath(); c.roundRect(2, 2, w - 4, h - 4, 8); c.fill(); c.stroke();
  }
  drawBadge(c) { if (this.badge.complete && this.badge.naturalWidth) c.drawImage(this.badge, 0, 0, 360, 400); }

  // The other job: a poster, with a sun over the hills.
  drawPoster(c) {
    c.save();
    c.beginPath(); c.rect(36, 36, 288, 268); c.clip();
    c.fillStyle = "#F6C453"; c.fillRect(36, 36, 288, 268);
    c.fillStyle = "#E8573F"; c.beginPath(); c.arc(214, 146, 62, 0, TAU); c.fill();
    for (const [colour, y, a, b] of [["#1BA572", 214, 34, .9], ["#0E6E4B", 254, 26, 2.6]]) {
      c.fillStyle = colour;
      c.beginPath(); c.moveTo(36, 310);
      for (let x = 36; x <= 326; x += 10) c.lineTo(x, y + Math.sin(x / 62 + b) * a);
      c.lineTo(326, 310); c.fill();
    }
    c.restore();
    c.fillStyle = NIB.colour;
    c.beginPath(); c.roundRect(28, 346, 5, 26, 2); c.fill();
    c.fillStyle = INK; c.font = "500 17px Ubuntu, system-ui, sans-serif"; c.textBaseline = "middle";
    c.fillText(NIB.app, 42, 360);
  }

  // The app's window: its bar, its tools, and the badge you make larger while the assistant draws.
  drawWindow(c) {
    const { w, h } = WINDOW;
    this.paper(c, w, h);
    c.fillStyle = INK;
    c.beginPath(); c.roundRect(2, 2, w - 4, 46, [8, 8, 0, 0]); c.fill();
    c.fillStyle = NIB.colour;
    c.beginPath(); c.roundRect(20, 14, 6, 22, 2); c.fill();
    c.fillStyle = IVORY; c.font = "500 21px Ubuntu, system-ui, sans-serif"; c.textBaseline = "middle";
    c.fillText(NIB.app, 38, 26);
    for (let i = 0; i < 3; i++) { c.beginPath(); c.arc(w - 26 - i * 24, 25, 6, 0, TAU); c.fill(); }
    c.fillStyle = "#D3CBB9"; c.fillRect(5, 48, 48, h - 53);
    c.fillStyle = INK;
    for (let i = 0; i < 5; i++) { c.beginPath(); c.roundRect(19, 68 + i * 40, 20, 20, i % 2 ? 10 : 4); c.fill(); }
    const r = 132 * this.big, x = 285, y = 208;
    if (this.badge.complete && this.badge.naturalWidth) c.drawImage(this.badge, 96, 96, 528, 528, x - r, y - r, r * 2, r * 2);
    c.strokeStyle = "#2F7BF5"; c.lineWidth = 3; c.strokeRect(x - r, y - r, r * 2, r * 2);
    c.fillStyle = IVORY;
    for (const [i, j] of [[-1, -1], [1, -1], [-1, 1], [1, 1]]) { c.beginPath(); c.rect(x + i * r - 6, y + j * r - 6, 12, 12); c.fill(); c.stroke(); }
  }

  draw(c) {
    const { W, u, cx, Wy, kind, arms, things } = this, sky = SKIES[isDark() ? "dark" : "light"], letter = 14;
    c.fillStyle = sky.moon;
    c.beginPath(); c.arc(cx, Wy - 250 * u, 262 * u, 0, TAU); c.fill();
    if (kind === 2) this.on(c, things[0], () => this.drawWindow(c));
    for (const a of arms) a.draw(c, ENGRAVED);
    if (kind === 2) {
      const [a] = arms, at = a.hold(), turn = .5 + Math.sin(now * 1.9) * .08, size = .78 * u;
      this.held(c, a, NIB, turn, size, () => { if (this.nib.complete && this.nib.naturalWidth) c.drawImage(this.nib, 0, 0, NIB.w, NIB.h); });
      this.drawPointer(c, ...this.corner);
    } else {
      things.forEach((s, i) => this.on(c, s, () => { this.paper(c, 360, 400); if (i) this.drawPoster(c); else this.drawBadge(c); }));
      arms.forEach((a, i) => { const [s, grip] = this.grips[i]; a.draw(c, ENGRAVED, this.front(a, a.hold(), s.turn, s.size, { ...SHEET, grip })); });
    }
    this.drawSea(c, arms);
    arms.forEach((a, i) => { // whose arm it is
      const [name, colour] = this.who[i], wide = this.tagWidth(c, name, letter);
      this.tag(c, name, colour, i ? W - wide - 14 : 14, this.H - letter * 1.95 - 12, letter, true);
    });
  }

  // Your own pointer, with your name.
  drawPointer(c, x, y) {
    c.save();
    c.translate(x, y);
    c.fillStyle = IVORY; c.strokeStyle = INK; c.lineWidth = 2.5; c.lineJoin = "round";
    c.beginPath();
    for (const [a, b] of [[0, 0], [0, 23], [6, 18], [10, 27], [15, 25], [11, 16], [18, 16]]) c.lineTo(a, b);
    c.closePath(); c.fill(); c.stroke();
    c.restore();
    this.tag(c, this.you, "#2F7BF5", Math.min(x + 14, this.W - this.tagWidth(c, this.you, 14) - 8), y + 26, 14, true);
  }
}

// ------------------------------------------------ the steps: an arm crawls along them as you scroll

class Steps extends Scene {
  constructor(el) {
    super(el);
    this.far = new Spring(.1, 30, 11); // how far along the arm is, from 0 to 1
    this.marks = $$("li", el);
  }
  alive() { return !quiet.matches; } // also asleep: it moves with the page, not by itself

  build() {
    const wide = this.wide = this.W > 820, at = $$("li b", this.el).map(b => { const r = this.place(b); return [r.x + r.w / 2, r.y + r.h / 2]; });
    const [first] = at, end = (...to) => to.map(([x, y]) => [at.at(-1)[0] + x, at.at(-1)[1] + y]);
    this.path = this.line(wide
      ? [[-160, first[1] - 6], ...at, ...end([130, -30], [206, -24], [244, 14], [222, 50], [186, 42], [184, 18])]
      : [[-120, first[1] - 74], [-20, first[1] - 72], ...at, ...end([8, 74], [2, 112], [-22, 118], [-30, 98], [-18, 88])]);
    this.length = (this.path.length - 1) * 4;
    // How far along each number is.
    this.stops = at.map(p => this.path.reduce((best, q, i) => { const d = Math.hypot(q[0] - p[0], q[1] - p[1]); return d < best[0] ? [d, i * 4] : best; }, [Infinity, 0])[1]);
    this.arm = new Arm({ L: this.length, root: wide ? 122 : 70, power: wide ? .62 : .5, seed: 5, N: Math.round(this.length / 11) });
  }

  // A smooth line through the points, with a point every 4 pixels.
  line(points) {
    const P = [points[0], ...points, points.at(-1)], fine = [];
    for (let i = 1; i < P.length - 2; i++) for (let k = 0; k < 40; k++) {
      const t = k / 40, [a, b, d, e] = [P[i - 1], P[i], P[i + 1], P[i + 2]];
      fine.push([0, 1].map(j => .5 * (2 * b[j] + (d[j] - a[j]) * t + (2 * a[j] - 5 * b[j] + 4 * d[j] - e[j]) * t * t + (3 * b[j] - a[j] - 3 * d[j] + e[j]) * t ** 3)));
    }
    const even = [fine[0]];
    let end = fine[0];
    for (const q of fine) for (let d; (d = Math.hypot(q[0] - end[0], q[1] - end[1])) >= 4;) { end = [mix(end[0], q[0], 4 / d), mix(end[1], q[1], 4 / d)]; even.push(end); }
    return even;
  }

  step(dt, t) {
    const { wide, arm, path } = this, r = this.el.getBoundingClientRect(), n = path.length - 1;
    const seen = wide ? (innerHeight * .8 - r.top - 160) / (innerHeight * .46) : (innerHeight * .72 - r.top - 120) / (r.height * .72);
    this.far.to = quiet.matches ? 1 : mix(.1, 1, clamp(seen));
    const tip = this.far.step(dt) * this.length;
    for (let i = 0; i <= arm.N; i++) {
      const q = clamp((tip - (arm.L - i * arm.ds)) / 4, -400, n - 1.01), k = Math.max(0, q | 0), f = q - k;
      const A = path[k], B = path[k + 1], before = path[Math.max(0, k - 3)], after = path[Math.min(n, k + 4)], m = Math.hypot(after[0] - before[0], after[1] - before[1]) || 1;
      const u = -(after[1] - before[1]) / m, v = (after[0] - before[0]) / m, sway = moving() ? Math.sin(q / 26 - t * 1.1) * 4 : 0;
      arm.X[i] = mix(A[0], B[0], f) + u * sway;
      arm.Y[i] = mix(A[1], B[1], f) + v * sway;
      arm.U[i] = u;
      arm.V[i] = v;
    }
    this.marks.forEach((mark, i) => mark.classList.toggle("on", tip > this.stops[i] + 30));
  }
  draw(c) { this.arm.draw(c, { ...ENGRAVED, halo: isDark() && IVORY }); }
}

// ------------------------------------------------ all together

// Brings the page's scenes to life. `data`: the examples' words and the pictures; `night`: whether the page is dark now.
export function start(data, night, stopped = false) {
  isDark = night;
  asleep = stopped;
  addEventListener("pointermove", e => { pointer.at = [e.clientX, e.clientY]; }, { passive: true });
  const surface = new Surface($(".hero"), data), rest = [[".deep", Deep], [".steps", Steps]].flatMap(([q, Kind]) => ($(q) ? [new Kind($(q))] : [])), three = $$(".pic").map((el, i) => new Way(el, i, data));
  const all = [surface, ...rest, ...three], lay = () => { if (!surface.empty) surface.hold(); all.forEach(scene => scene.size()); };
  lay();
  document.fonts?.ready.then(lay); // the words may take other lines in their own type
  quiet.addEventListener("change", () => { surface.finish?.(); all.forEach(scene => scene.size()); wake(); });

  if (!surface.empty) {
    let width = innerWidth;
    addEventListener("resize", () => { if (innerWidth !== width) { width = innerWidth; surface.hold(); } });
    $$(".chips button").forEach((button, i) => button.addEventListener("click", () => surface.ask(i, true)));
    // The first example: at once where the octopus is beside the words, else when it comes into view.
    const first = () => { if (!surface.begun) surface.ask(0); };
    if (!moving()) first();
    else if (beside.matches) setTimeout(first, 600);
    else new IntersectionObserver((seen, watch) => { if (seen.some(one => one.isIntersecting)) { watch.disconnect(); first(); } }).observe($(".chips"));
  }
  return {
    get asleep() { return asleep; },
    paint() { all.forEach(scene => scene.paint()); },
    // Puts it to sleep, with what it was doing done, or wakes it.
    rest(still) {
      asleep = still;
      if (still) { surface.finish?.(); surface.settle(); surface.lid = 1; }
      this.paint();
      wake();
    },
  };
}
