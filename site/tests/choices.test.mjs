// The guesses made for the visitor, and what they chose.
import assert from "node:assert/strict";
import test from "node:test";
import { keep, mediaFor, recall, systemOf } from "../choices.js";

test("the installation shown first is the visitor's system's", () => {
  for (const [platform, agent, system] of [
    ["Windows", "", "windows"], ["Win32", "", "windows"], ["macOS", "", "mac"], ["MacIntel", "", "mac"], ["Linux", "", "linux"], ["Linux x86_64", "X11", "linux"], ["Chrome OS", "", "linux"], ["", "", "windows"],
    ["Linux armv8l", "Mozilla/5.0 (Linux; Android 16)", "windows"], ["iPhone", "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X)", "windows"],
  ]) assert.equal(systemOf(platform, agent), system, `${platform} ${agent}`);
});

test("a picture follows the theme chosen here, else the system's", () => {
  const media = "(max-width: 600px) and (prefers-color-scheme: dark)";
  assert.equal(mediaFor(media, undefined), media);
  assert.equal(mediaFor(media, "dark"), "(max-width: 600px) and (min-width: 0px)");
  assert.equal(mediaFor(media, "light"), "(max-width: 600px) and (max-width: 0px)");
});

test("without a place to keep things, nothing breaks", () => {
  const kept = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", { configurable: true, get() { throw new Error("not allowed"); } });
  try {
    keep("theme", "dark");
    assert.equal(recall("theme"), null);
  } finally {
    kept ? Object.defineProperty(globalThis, "localStorage", kept) : delete globalThis.localStorage;
  }
});
