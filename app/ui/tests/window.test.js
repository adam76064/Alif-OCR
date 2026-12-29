import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { anyThere, readPages } from "../src/ranges.ts";
import { WORDS } from "../src/words.js";

test("pages are read as people write them", () => {
  assert.deepEqual(readPages(""), []);
  assert.deepEqual(readPages(" 5-120 "), [[5, 120]]);
  assert.deepEqual(readPages("٣، ٧، ١٠ – ٢٠"), [[3, 3], [7, 7], [10, 20]]);
  assert.deepEqual(readPages("20-10 4"), [[10, 20], [4, 4]]);
  for (const wrong of ["all", "0", "3-", "1.5", "0-4"]) assert.equal(readPages(wrong), null, wrong);
});

test("pages after the end are told of", () => {
  assert.equal(anyThere([], 3), true);
  assert.equal(anyThere([[3, 9]], 3), true);
  assert.equal(anyThere([[4, 9]], 3), false);
});

test("every Arabic font has its copy for WebKit on Linux, made by tools/level_fonts.py", () => {
  const read = (name) => readFileSync(new URL(`../${name}`, import.meta.url), "utf8");
  const faces = (css) => css.replace(/src:.*/g, "").match(/font-family[^}]*/g);
  const used = read("src/main.ts").match(/@fontsource\/[\w-]+\/arabic-\d+\.css/g);
  assert.deepEqual(faces(read("src/level/level.css")).sort(), used.flatMap((name) => faces(read(`node_modules/${name}`))).sort());
});

test("both languages have the same words", () => {
  assert.deepEqual(Object.keys(WORDS.ar).sort(), Object.keys(WORDS.en).sort());
});

test("no word is written twice, as the second would win", () => {
  const names = readFileSync(new URL("../src/words.js", import.meta.url), "utf8").match(/^ {2}\w+(?=: \[)/gm);
  assert.deepEqual(names.filter((name, i) => names.indexOf(name) !== i), []);
});

test("every word the window asks for is there", () => {
  const src = new URL("../src/", import.meta.url);
  const files = readdirSync(src, { recursive: true }).filter((name) => /\.(svelte|ts|js)$/.test(name));
  const missing = files.flatMap((name) => [...readFileSync(new URL(name.replaceAll("\\", "/"), src), "utf8").matchAll(/\bw\("(\w+)"/g)].map((m) => m[1]).filter((word) => !(word in WORDS.en)));
  assert.deepEqual(missing, []);
});

test("no class has its place set in two parts of the style sheet, as one screen would spoil another", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8").replace(/@media[^{]*\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, "");
  const seen = [...css.matchAll(/^(\.[\w-]+) \{([^}]*)\}/gm)].filter((m) => /(^|[\s;])(display|max-width|margin|position):/.test(m[2])).map((m) => m[1]);
  assert.deepEqual(seen.filter((name, i) => seen.indexOf(name) !== i), []);
});
