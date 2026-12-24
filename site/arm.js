// A tentacle that moves: the icon's engraving, laid on a line that bends.
// Everything drawn on it is kept as (distance from the root, offset from the middle), so it follows the bend.

export const TAU = Math.PI * 2;
export const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
export const mix = (a, b, t) => a + (b - a) * t;

// Numbers that look random and are the same at every visit.
function random(seed) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// A value that follows its target, and swings past it a little.
export class Spring {
  constructor(value, pull = 46, drag = 10.5) {
    this.v = this.to = value;
    this.speed = 0;
    this.pull = pull;
    this.drag = drag;
  }
  step(dt) {
    this.speed += (this.pull * (this.to - this.v) - this.drag * this.speed) * dt;
    this.v += this.speed * dt;
    return this.v;
  }
  jump(value) { this.v = this.to = value; this.speed = 0; }
}

const SHAPE = {
  x: 0, y: 0, // where its root is
  L: 700, root: 120, tip: 5, power: .85, // its length, how thick it is at each end, and how it thins
  side: 1, // which side the suckers are on
  grip: .72, curl: 5, // how far along the curl begins, and how tight it is
  heading: -Math.PI / 2, point: -Math.PI / 2, // its direction at the root and at the grip
  lean: 0, free: [-1.25, 1.25], // the bend it goes back to, and how far its root may turn
  sway: .5, pace: .7, phase: 0, // how it moves when it has nothing to do
  seed: 1, N: 84, plain: false, // the engraving's; the pieces of its line; only the outline, for those far away
};

export class Arm {
  constructor(shape) {
    Object.assign(this, SHAPE, shape);
    this.calm = 1; // 0 stops the sway
    this.drop = 0; // how far under the water it is
    this.rest = [this.heading, this.lean, 0];
    this.bend = [...this.rest];
    const n = this.N + 1;
    for (const k of ["X", "Y", "U", "V"]) this[k] = new Float32Array(n); // the line's points, and which way is across
    this.ds = this.L / this.N;
    this.H = Float32Array.from({ length: n }, (_, i) => this.half(i * this.ds));
    this.tx = new Spring(this.x);
    this.ty = new Spring(this.y);
    this.curling = new Spring(this.curl, 40, 11);
    if (!this.plain) this.engrave();
  }

  // Half its thickness, `s` along it.
  half(s) { return (this.tip + (this.root - this.tip) * (1 - clamp(s / this.L)) ** this.power) / 2; }

  // The hatching and the suckers.
  engrave() {
    const r = random(this.seed), u = (a, b) => a + (b - a) * r(), { L, ds, N, side } = this, half = s => this.half(s);
    this.layers = { ink: [], flecks: [], rims: [], rings: [], holes: [], lights: [] };
    const put = (name, points) => { // for each point: the piece of the line it is on, how far along it, how far across
      const at = new Float32Array(points.length * 3);
      points.forEach(([s, w], i) => {
        const q = clamp(s / ds, 0, N - .001), k = q | 0;
        at.set([k, q - k, w * side], i * 3);
      });
      this.layers[name].push({ start: points[0][0], at });
    };
    const sliver = (name, s, across, length, inward, width) => { // one cut of the engraver's tool
      const a = [], b = [];
      for (let k = 0; k <= 3; k++) {
        const t = k / 3, q = Math.min(L, s + length * t), c = (across + inward * t ** 1.35) * half(q), w = width * (1 - t) ** .8 / 2;
        a.push([q, c - w]);
        b.push([q, c + w]);
      }
      put(name, a.concat(b.reverse()));
    };
    for (let s = 0; s < L;) { // the back's shade
      const h = half(s), swell = .5 + .5 * Math.sin(s / (h * 1.7 + 8) + 1.3) * Math.cos(s / (h * 4.3 + 8)), d = (.12 + .32 * swell) * u(.55, 1.25);
      sliver("ink", s, -1.02, h * u(.45, .95) * (.6 + d), d, Math.max(.8, h * u(.06, .12)));
      s += Math.max(2.4, h * u(.1, .19));
    }
    for (let s = half(0) * .3; s < L;) { // the marks in the middle
      const h = half(s);
      if (h > 7) {
        const at = u(-.6, -.1), n = 2 + (r() * 3 | 0);
        for (let k = 0; k < n; k++) sliver("ink", s + k * h * .09, at + k * .085, h * u(.35, .8), u(.05, .13), Math.max(.8, h * u(.035, .06)));
      }
      s += Math.max(6, h * u(.5, 1));
    }
    for (let s = 0; s < L;) { // the shade by the suckers
      const h = half(s);
      if (h > 3) sliver("ink", s, .7, h * u(.25, .5), -u(.25, .55), Math.max(.8, h * u(.06, .1)));
      s += Math.max(2.4, h * u(.11, .2));
    }
    for (let s = 0; s < L;) { // the light on the dark edge
      const h = half(s);
      if (h > 5) sliver("flecks", s, u(.84, .95), h * u(.18, .42), u(-.05, .02), Math.max(.7, h * u(.035, .075)));
      s += Math.max(3, h * u(.18, .36));
    }
    const ellipse = (name, s, a, b, along = 0, across = 0, n = 14) =>
      put(name, Array.from({ length: n }, (_, k) => [s + along + a * Math.cos(TAU * k / n), half(s) * .5 + across + b * Math.sin(TAU * k / n)]));
    for (let s = 0; s < L - 2;) { // the suckers
      const q = half(s) * .31;
      if (q < .7) break;
      s += q * 1.3;
      const rim = Math.max(1, q * .3);
      ellipse("rims", s, q + rim, q * .94 + rim);
      ellipse("rings", s, q, q * .94);
      ellipse("holes", s, q * .5, q * .46, -q * .04, q * .06);
      if (q > 5) ellipse("lights", s, q * .24, q * .2, -q * .12, q * .14, 8);
      s += q * 1.42;
    }
  }

  // Lays the line: it starts at (x, y), bends as `bend` says, comes to its grip in the direction `point`, and curls.
  lay(t, bend = this.bend, upto = this.N) {
    const { N, ds, L, X, Y, U, V } = this, before = this.grip * L, after = L - before;
    const curl = this.curling.v * this.side, all = this.point - bend[0];
    let a = bend[0], x = this.x, y = this.y;
    for (let i = 0; i <= upto; i++) {
      const s = i * ds;
      X[i] = x; Y[i] = y; U[i] = -Math.sin(a); V[i] = Math.cos(a);
      const wave = this.sway * this.calm * Math.sin(TAU * 1.15 * s / L - t * this.pace * 1.7 + this.phase) * Math.min(1, s / L * 3) * TAU / L;
      let k; // how much it bends here
      if (s < before) {
        const z = 2 * s / before - 1;
        k = (all + bend[1] * z + bend[2] * (1.5 * z * z - .5)) / before + wave;
      } else {
        const q = (s - before) / after;
        k = curl * 2 * q / after + (all + bend[1] + bend[2]) / before * (1 - q) ** 4 + wave * (1 - q);
      }
      const middle = a + k * ds / 2;
      x += Math.cos(middle) * ds;
      y += Math.sin(middle) * ds;
      a += k * ds;
    }
  }

  // Bends the line until its grip is at the target; what is left free goes back to rest.
  reach(t, rounds = 2) {
    const g = Math.round(this.grip * this.N), p = this.bend, weight = [1, 1.6, 1.6], nudge = .002;
    const at = q => { this.lay(t, q, g); return [this.X[g], this.Y[g]]; };
    for (let n = 0; n < rounds; n++) {
      const o = at(p), miss = [this.tx.v - o[0], this.ty.v + this.drop - o[1]], J = [[], []]; // J: how each bend moves the grip
      for (let i = 0; i < 3; i++) {
        const q = p.slice();
        q[i] += nudge;
        const moved = at(q);
        J[0][i] = (moved[0] - o[0]) / nudge;
        J[1][i] = (moved[1] - o[1]) / nudge;
      }
      const A = [0, 1].map(a => [0, 1].map(b => weight.reduce((v, w, i) => v + J[a][i] * w * J[b][i], a === b ? 2500 : 0)));
      const det = A[0][0] * A[1][1] - A[0][1] * A[1][0];
      const solve = v => {
        const f = [(A[1][1] * v[0] - A[0][1] * v[1]) / det, (A[0][0] * v[1] - A[1][0] * v[0]) / det];
        return weight.map((w, i) => w * (J[0][i] * f[0] + J[1][i] * f[1]));
      };
      const go = solve(miss), back = this.rest.map((v, i) => (v - p[i]) * .06);
      const off = solve([0, 1].map(a => J[a].reduce((v, j, i) => v + j * back[i], 0)));
      for (let i = 0; i < 3; i++) {
        const [low, high] = i ? [-5, 5] : this.free;
        p[i] = clamp(p[i] + clamp(go[i] + back[i] - off[i], -.22, .22), this.rest[i] + low, this.rest[i] + high);
      }
    }
    this.lay(t);
  }

  step(t, dt) {
    this.tx.step(dt);
    this.ty.step(dt);
    this.curling.step(dt);
    this.reach(t);
  }

  // The middle of the curl, where it holds things.
  hold() {
    let x = 0, y = 0, n = 0;
    for (let i = Math.round(this.N * (this.grip + (1 - this.grip) * .45)); i <= this.N; i++, n++) { x += this.X[i]; y += this.Y[i]; }
    return [x / n, y / n];
  }

  // The outline, `a` wider on the back and `b` on the suckers' side, from the point `i0` to the tip.
  outline(c, a, b, i0) {
    const { X, Y, U, V, H, N, side } = this, R = this.root / 2;
    const to = (i, w) => c.lineTo(X[i] + U[i] * w, Y[i] + V[i] * w), more = (v, h) => v * Math.min(1, .35 + .65 * h / R);
    c.beginPath();
    for (let i = i0; i <= N; i++) to(i, -(H[i] + more(a, H[i])) * side);
    const turn = Math.atan2(-U[N], V[N]);
    c.arc(X[N], Y[N], H[N] + a * .35, turn - side * Math.PI / 2, turn + side * Math.PI / 2, side < 0);
    for (let i = N; i >= i0; i--) to(i, (H[i] + more(b, H[i])) * side);
    c.closePath();
    c.fill();
  }

  // Draws it in `colours`: body, ink, and maybe ring and halo. With `from`, only what comes after: the part that lies over what it holds.
  draw(c, colours, from = 0) {
    const { X, Y, U, V, H, N, side } = this, i0 = Math.round(from * N), line = Math.max(1.8, this.root * .024);
    if (this.plain) { c.fillStyle = colours.body; this.outline(c, 0, 0, i0); return; }
    if (colours.halo) { c.fillStyle = colours.halo; this.outline(c, line * 2.1, line * 2.3, i0); }
    c.fillStyle = colours.ink;
    this.outline(c, line, line * 1.3, i0 && i0 + 1);
    c.fillStyle = colours.body;
    this.outline(c, 0, 0, i0);

    c.fillStyle = colours.ink; // the dark strip behind the suckers
    c.beginPath();
    for (let i = i0; i <= N; i++) { const w = H[i] * (.66 + .05 * Math.sin(i * 1.9)) * side; c.lineTo(X[i] + U[i] * w, Y[i] + V[i] * w); }
    for (let i = N; i >= i0; i--) c.lineTo(X[i] + U[i] * H[i] * side, Y[i] + V[i] * H[i] * side);
    c.closePath();
    c.fill();

    const { ink, body, ring = body } = colours;
    for (const [name, colour] of [["ink", ink], ["flecks", body], ["rims", ink], ["rings", ring], ["holes", ink], ["lights", body]]) {
      c.fillStyle = colour;
      c.beginPath();
      for (const { start, at } of this.layers[name]) {
        if (start < i0 * this.ds) continue;
        for (let j = 0; j < at.length; j += 3) {
          const k = at[j], f = at[j + 1], w = at[j + 2], u = mix(U[k], U[k + 1], f), v = mix(V[k], V[k + 1], f);
          const x = mix(X[k], X[k + 1], f) + u * w, y = mix(Y[k], Y[k + 1], f) + v * w;
          j ? c.lineTo(x, y) : c.moveTo(x, y);
        }
        c.closePath();
      }
      c.fill();
    }
  }
}
