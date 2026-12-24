// The tentacle: it gets where it is sent, whatever its size, and is drawn the same at every visit.
import assert from "node:assert/strict";
import test from "node:test";
import { Arm, Spring, clamp } from "../arm.js";

const settle = (arm, steps = 150) => { for (let i = 0; i < steps; i++) arm.step(i / 30, 1 / 30); return arm; };
const grip = arm => { const g = Math.round(arm.grip * arm.N); return [arm.X[g], arm.Y[g]]; };

test("a spring comes to rest on its target", () => {
  const spring = new Spring(0);
  spring.to = 100;
  let most = 0;
  for (let i = 0; i < 200; i++) most = Math.max(most, spring.step(1 / 30));
  assert.ok(Math.abs(spring.v - 100) < .5);
  assert.ok(most > 100 && most < 140, "it swings past it a little");
});

// Softly, not to the pixel: what it holds is placed by where its curl is.
test("the arm's grip reaches where it is sent", () => {
  for (const [x, y] of [[0, -450], [170, -420], [-170, -420]]) {
    const arm = new Arm({ sway: 0 });
    arm.tx.to = x;
    arm.ty.to = y;
    const [a, b] = grip(settle(arm));
    assert.ok(Math.hypot(a - x, b - y) < 20, `sent to ${x}, ${y}, it is at ${a}, ${b}`);
  }
});

test("its line stays a line, at any size and when sent too far", () => {
  for (const L of [120, 700, 2400]) for (const far of [0, 5000]) {
    const arm = settle(new Arm({ L, root: L / 6 }), 60);
    arm.tx.to = far;
    settle(arm, 60);
    assert.ok([...arm.X, ...arm.Y].every(Number.isFinite));
    for (let i = 1; i <= arm.N; i++) assert.ok(Math.abs(Math.hypot(arm.X[i] - arm.X[i - 1], arm.Y[i] - arm.Y[i - 1]) - arm.ds) < .01);
  }
});

test("it thins from the root to the tip, and is engraved the same each time", () => {
  const [a, b] = [new Arm({ seed: 7 }), new Arm({ seed: 7 })];
  for (let i = 1; i <= a.N; i++) assert.ok(a.H[i] <= a.H[i - 1]);
  assert.deepEqual(a.layers, b.layers);
  assert.ok(a.layers.rings.length > 20);
  assert.equal(new Arm({ plain: true }).layers, undefined);
});

test("clamp keeps a number between two others", () => assert.deepEqual([clamp(-1), clamp(.5), clamp(9, 0, 4)], [0, .5, 4]));
