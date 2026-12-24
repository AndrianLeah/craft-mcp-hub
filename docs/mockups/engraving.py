"""Draws octopus arms in the manner of the icon: ivory and ink, flat, with engraved shading.

The icon (assets/icons/source) is one drawing with its eight arms where they are. The landing page
needs arms of other shapes: one that hands over a sheet, one that lies across the page with its
suckers as the marks of a list. This makes them from a line and two widths, as SVG paths:

    python docs/mockups/engraving.py <folder>     writes every arm of ARMS as an SVG

The same arm always comes out the same: the shading's irregularities are seeded.
"""

import math
import random
import sys
from pathlib import Path

INK, IVORY = "#0B0B0C", "#EFE9DC"


def spline(points, step=2.0):
    """A smooth line through the points (Catmull-Rom, centripetal), sampled every `step` units."""
    p = [points[0]] + list(points) + [points[-1]]
    p[0] = (2 * points[0][0] - points[1][0], 2 * points[0][1] - points[1][1])
    p[-1] = (2 * points[-1][0] - points[-2][0], 2 * points[-1][1] - points[-2][1])
    dense = []
    for i in range(1, len(p) - 2):
        p0, p1, p2, p3 = p[i - 1:i + 3]
        t0 = 0.0
        t1 = t0 + math.dist(p0, p1) ** 0.5
        t2 = t1 + math.dist(p1, p2) ** 0.5
        t3 = t2 + math.dist(p2, p3) ** 0.5
        for k in range(60):
            t = t1 + (t2 - t1) * k / 60

            def mix(a, b, ta, tb):
                return tuple((tb - t) / (tb - ta) * a[j] + (t - ta) / (tb - ta) * b[j] for j in (0, 1))
            a1, a2, a3 = mix(p0, p1, t0, t1), mix(p1, p2, t1, t2), mix(p2, p3, t2, t3)
            b1, b2 = mix(a1, a2, t0, t2), mix(a2, a3, t1, t3)
            dense.append(mix(b1, b2, t1, t2))
    dense.append(tuple(points[-1]))
    # Even steps along the line.
    out, carry = [dense[0]], 0.0
    for a, b in zip(dense, dense[1:]):
        d = math.dist(a, b)
        while carry + d >= step:
            f = (step - carry) / d
            a = (a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f)
            out.append(a)
            d = math.dist(a, b)
            carry = 0.0
        carry += d
    return out


class Arm:
    def __init__(self, points, root, tip=3.0, side=1, power=0.9, seed=7, marks=None, radius=0.0, contour=False, step=2.0):
        """`points`: the middle line, from the body to the tip. `root`, `tip`: the widths at its ends.
        `side`: the side of the suckers (1: right of the way it runs). `marks`: where large, blank
        suckers go in the middle of the arm, `radius` wide, for a number each: ("x", 116) is where the
        line is at x 116. `contour`: an ivory line around it, for a dark ground, where the ink has no edge."""
        self.line = spline(points, step)
        self.step, self.side, self.seed = step, side, seed
        self.n = len(self.line)
        self.length = (self.n - 1) * step
        self.root, self.tip, self.power = root, tip, power
        self.radius, self.contour = radius, contour
        self.marks = [min(range(self.n), key=lambda i: abs(self.line[i][axis == "y"] - v)) * step for axis, v in marks or ()]
        self.normals = []
        for i in range(self.n):
            a, b = self.line[max(0, i - 2)], self.line[min(self.n - 1, i + 2)]
            dx, dy = b[0] - a[0], b[1] - a[1]
            d = math.hypot(dx, dy) or 1.0
            self.normals.append((-dy / d, dx / d))

    def half(self, s):
        """Half the width at `s` along the line."""
        u = min(1.0, max(0.0, s / self.length))
        return (self.tip + (self.root - self.tip) * (1 - u) ** self.power) / 2

    def at(self, s, across):
        """The point at `s` along the line, `across` from the middle in half widths: -1 is the back, 1 the suckers' edge."""
        i = min(self.n - 1.0001, max(0.0, s / self.step))
        k, f = int(i), i - int(i)
        a, b = self.line[k], self.line[k + 1]
        na, nb = self.normals[k], self.normals[k + 1]
        h = self.half(s) * across * self.side
        return (a[0] + (b[0] - a[0]) * f + (na[0] + (nb[0] - na[0]) * f) * h,
                a[1] + (b[1] - a[1]) * f + (na[1] + (nb[1] - na[1]) * f) * h)

    # ---- the pieces, each a closed list of points

    def outline(self, back, front, s0, s1, every=3):
        """The body from s0 to s1, `back` and `front` units wider than the arm on each side."""
        a, b = [], []
        s = s0
        while True:
            h = self.half(s)
            ease = min(1.0, 0.35 + 0.65 * h / (self.root / 2))
            a.append(self.at(s, -(h + back * ease) / h))
            b.append(self.at(s, (h + front * ease) / h))
            if s >= s1:
                break
            s = min(s1, s + self.step * every)
        return a + b[::-1]

    def sliver(self, s, across, length, inward, width):
        """One stroke of the burin: thick where it starts, at the edge, and nothing where it ends."""
        if s < self.drawn:
            return []
        n = 5
        left, right = [], []
        for k in range(n + 1):
            t = k / n
            c = across + inward * (t ** 1.35)
            p = self.at(s + length * t, c)
            q = self.at(s + length * t + 1.0, c + inward * 0.02)
            dx, dy = q[0] - p[0], q[1] - p[1]
            d = math.hypot(dx, dy) or 1.0
            w = width * (1 - t) ** 0.8 / 2
            left.append((p[0] - dy / d * w, p[1] + dx / d * w))
            right.append((p[0] + dy / d * w, p[1] - dx / d * w))
        return left + right[::-1]

    def hatching(self, s0, s1):
        out, rng = [], self.rng
        # The back: strokes that leave the edge and lean along the arm, deeper where the arm bends.
        s = s0 - 30
        while s < s1:
            h = self.half(s)
            swell = 0.5 + 0.5 * math.sin(s / (h * 1.7 + 8) + 1.3) * math.cos(s / (h * 4.3 + 8))
            depth = (0.1 + 0.24 * swell + 0.24 * self.bend(s)) * rng.uniform(0.55, 1.25)
            length = h * rng.uniform(0.45, 0.95) * (0.6 + depth)
            if s >= s0 - 1:
                out.append(self.sliver(s, -1.02, min(length, s1 - s), depth, max(0.8, h * rng.uniform(0.06, 0.12))))
            s += max(1.8, h * rng.uniform(0.09, 0.17))
        # Loose strokes inside, along the arm, in small groups that follow its form.
        s = s0 + self.half(s0) * 0.3
        while s < s1:
            h = self.half(s)
            if h > 7:
                start = rng.uniform(-0.6, -0.1)
                for k in range(rng.randint(2, 4)):
                    at = s + k * h * 0.09
                    out.append(self.sliver(at, start + k * 0.085, max(1, min(h * rng.uniform(0.35, 0.8), s1 - at)), rng.uniform(0.05, 0.13),
                                           max(0.8, h * rng.uniform(0.035, 0.06))))
            s += max(6.0, h * rng.uniform(0.5, 1.0))
        return out

    def underside(self, s0, s1):
        """The shade the suckers sit in: ink from under them to the edge, and ivory flecks left in it."""
        ink = [[]]
        flecks, s, rng = [], s0, self.rng
        while s < s1:
            h = self.half(s)
            if h > 5:
                flecks.append(self.sliver(s, rng.uniform(0.84, 0.95), min(h * rng.uniform(0.18, 0.42), s1 - s), rng.uniform(-0.05, 0.02), max(0.7, h * rng.uniform(0.035, 0.075))))
            s += max(2.4, h * rng.uniform(0.16, 0.34))
        # Strokes that bring the shade up between the suckers.
        s = s0
        while s < s1:
            h = self.half(s)
            if h > 3:
                ink.append(self.sliver(s, 0.7, min(h * rng.uniform(0.25, 0.5), s1 - s), -rng.uniform(0.25, 0.55), max(0.8, h * rng.uniform(0.06, 0.1))))
            s += max(1.8, h * rng.uniform(0.1, 0.18))
        return ink, flecks

    def shadow(self, s0, s1):
        """The ink under the suckers, along the edge."""
        inner, outer, s = [], [], s0
        while True:
            h = self.half(s)
            wave = 0.06 * math.sin(s / (h * 0.42 + 1)) if h > 5 else 0
            inner.append(self.at(s, 0.66 + wave))
            outer.append(self.at(s, 1.0))
            if s >= s1:
                break
            s = min(s1, s + self.step * 2)
        return inner + outer[::-1]

    def bend(self, s):
        """How sharply the arm turns at `s`, from 0 to 1."""
        i = int(min(self.n - 13, max(12, s / self.step)))
        a, b = self.normals[i - 12], self.normals[i + 12]
        turn = math.acos(max(-1.0, min(1.0, a[0] * b[0] + a[1] * b[1])))
        return min(1.0, turn / 0.9)

    def ellipse(self, s, across, along, over, grow=0.0, shift=(0.0, 0.0), points=20):
        """An ellipse lying on the arm; `along` and `over` in units, `shift` in the same."""
        c = self.at(s, across)
        i = int(min(self.n - 1, max(0, s / self.step)))
        nx, ny = self.normals[i]
        tx, ty = ny, -nx
        nx, ny = nx * self.side, ny * self.side
        cx = c[0] + tx * shift[0] + nx * shift[1]
        cy = c[1] + ty * shift[0] + ny * shift[1]
        a, b = max(0.1, along + grow), max(0.1, over + grow)
        return [(cx + tx * a * math.cos(q) + nx * b * math.sin(q), cy + ty * a * math.cos(q) + ny * b * math.sin(q))
                for q in (2 * math.pi * k / points for k in range(points))]

    def chain(self):
        """Where the suckers are: (distance, radius). They leave room for the marks."""
        out, s = [], 0.0
        while s < self.length - 2:
            r = self.half(s) * 0.31
            if r < 0.7:
                break
            s += r * 1.3
            if all(abs(s - mark) > self.radius * 1.12 + r for mark in self.marks):
                out.append((s, r))
            s += r * 1.42
        return out

    def paths(self, s0=0.0, s1=None):
        """The drawing between two distances, as (colour, SVG path data), from the bottom up."""
        s1 = self.length if s1 is None else s1
        self.rng, self.drawn = random.Random(self.seed), s0
        line = max(1.6, self.root * 0.022)
        strokes = self.hatching(0, s1)
        shade, flecks = self.underside(0, s1)
        shade[0] = self.shadow(s0, s1)
        around = [(IVORY, [self.outline(line * 2.1, line * 2.3, s0, s1)])] if self.contour else []
        # A part's ink edge starts a little after its paper, so that no line shows where it lies on the whole arm.
        layers = around + [(INK, [self.outline(line, line * 1.3, s0 + 4 if s0 else 0, s1)]), (IVORY, [self.outline(0, 0, s0, s1)]),
                  (INK, strokes), (INK, shade), (IVORY, flecks)]
        rims, rings, holes, lights = [], [], [], []
        for s, r in self.chain():
            if not s0 <= s <= s1:
                continue
            rims.append(self.ellipse(s, 0.5, r, r * 0.94, max(1.0, r * 0.3)))
            rings.append(self.ellipse(s, 0.5, r, r * 0.94))
            holes.append(self.ellipse(s, 0.5, r * 0.5, r * 0.46, shift=(-r * 0.04, r * 0.06)))
            if r > 6:
                lights.append(self.ellipse(s, 0.5, r * 0.24, r * 0.2, shift=(-r * 0.12, r * 0.14), points=12))
        for s in self.marks:
            if s0 <= s <= s1:
                rims.append(self.ellipse(s, 0, self.radius, self.radius, self.radius * 0.16, points=40))
                rings.append(self.ellipse(s, 0, self.radius, self.radius, points=40))
        layers += [(INK, rims), (IVORY, rings), (INK, holes), (IVORY, lights)]
        return [(colour, data(shapes)) for colour, shapes in ((colour, [shape for shape in shapes if shape]) for colour, shapes in layers) if shapes]


def data(shapes):
    out = []
    for shape in shapes:
        out.append("M" + "L".join(f"{x:.1f} {y:.1f}" for x, y in shape) + "Z")
    return "".join(out)


def svg(layers, width, height, x=0, y=0):
    body = "".join(f'<path fill="{colour}" d="{d}"/>' for colour, d in layers)
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="{x} {y} {width} {height}">{body}</svg>'


# name: (the arm, its picture's width and height, where the part in front of what it holds starts)
ARMS = {
    # The hero: in from the right edge, under the sheet, and over its corner.
    "hand": (Arm([(760, 500), (650, 545), (520, 560), (390, 520), (290, 420), (225, 300), (190, 190), (175, 110),
                  (195, 48), (250, 30), (292, 62), (290, 108), (258, 124), (238, 106)], 180, 4, seed=11), 720, 660, 860),
    # What happens when you ask: across the page, with a sucker for each step.
    "steps": (Arm([(-60, 112), (116, 104), (290, 128), (444, 122), (610, 92), (772, 94), (940, 120), (1100, 106), (1230, 76), (1320, 72),
                   (1372, 104), (1364, 150), (1322, 160), (1300, 134), (1316, 116)], 124, 4, power=0.62, seed=5,
                  marks=[("x", 116), ("x", 444), ("x", 772), ("x", 1100)], radius=31, contour=True), 1440, 200, None),
    # The same on a phone: in from the left edge, and down that side.
    "steps-tall": (Arm([(-110, 46), (-50, 38), (8, 48), (42, 84), (50, 130), (42, 210), (48, 304), (56, 400), (48, 492), (40, 586), (48, 680), (58, 760), (52, 810), (28, 822), (16, 802), (28, 788)],
                       70, 4, power=0.5, seed=5, marks=[("y", 116), ("y", 304), ("y", 492), ("y", 680)], radius=24, contour=True), 100, 840, None),
}


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for name, (arm, w, h, front) in ARMS.items():
        (out / f"{name}.svg").write_text(svg(arm.paths(), w, h), encoding="utf-8")
        if front:
            (out / f"{name}-front.svg").write_text(svg(arm.paths(front), w, h), encoding="utf-8")
        print(name, round(arm.length))


if __name__ == "__main__":
    main()
