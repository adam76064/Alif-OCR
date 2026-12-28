import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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

test("no Arabic word ends in tashkeel, which WebKit on Linux draws too low", () => {
  const text = (word) => (typeof word === "object" ? Object.values(word).map(text).join("\n") : String(word));
  assert.equal(text(WORDS.ar).match(/\S*[\u064B-\u0652](?![\u0621-\u065F])/), null);
});

test("both languages have the same words", () => {
  assert.deepEqual(Object.keys(WORDS.ar).sort(), Object.keys(WORDS.en).sort());
});

test("no word is written twice, as the second would win", () => {
  const names = readFileSync(new URL("../src/words.js", import.meta.url), "utf8").match(/^ {2}\w+(?=: \[)/gm);
  assert.deepEqual(names.filter((name, i) => names.indexOf(name) !== i), []);
});
