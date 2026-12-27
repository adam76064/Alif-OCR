import assert from "node:assert/strict";
import { test } from "node:test";
import { choicesFor, spotsOf, wordAt, withWord } from "../src/review/spots.ts";

const line = (more) => ({
  id: 1, bbox: { x0: 0, y0: 0, x1: 100, y1: 10 }, ocr_text: "قال الشاعر قديما", text: "قال الشاعر قديما", doubts: [1],
  guesses: [{ word: "الشاعر", instead: ["الشاغر"] }], words: [[80, 100], [40, 75], [0, 35]], reviewed: false, vowelled: false, ...more,
});

test("every word has its place and its doubt", () => {
  const spots = spotsOf(line());
  assert.deepEqual(spots.map((s) => s.across), [[80, 100], [40, 75], [0, 35]]);
  assert.deepEqual(spots.map((s) => s.doubt), [false, true, false]);
  assert.deepEqual(spotsOf(line({ reviewed: true })).map((s) => s.doubt), [false, false, false]);
});

test("a changed word keeps the place of the one it replaced", () => {
  const spots = spotsOf(line({ text: "قال الشاغر قديما" }));
  assert.deepEqual(spots.map((s) => [s.read, s.doubt]), [[0, false], [null, false], [2, false]]);
  assert.deepEqual(spots[1].across, [40, 75]);
});

test("words that were split or added share the room that is there", () => {
  const split = spotsOf(line({ text: "قال ال شاعر قديما" }));
  assert.equal(split[1].across[1], 75);
  assert.equal(split[2].across[0], 40);
  assert.ok(split[1].across[0] > split[2].across[1]);
  const added = spotsOf(line({ text: "قال أيها الشاعر قديما" }));
  assert.deepEqual(added[1].across, [75, 80]);
  assert.deepEqual(spotsOf(line({ text: "" })), []);
});

test("without known places the words are spread by their length", () => {
  const spots = spotsOf(line({ words: [], ocr_text: "ab cd", text: "ab cd" }));
  assert.deepEqual(spots.map((s) => s.across), [[0, 40], [60, 100]]);
  const arabic = spotsOf(line({ words: [] }));
  assert.equal(arabic[0].across[1], 100);
  assert.equal(arabic[2].across[0], 0);
});

test("tashkeel the app added does not settle a doubt", () => {
  const spots = spotsOf(line({ vowelled: true, text: "قَالَ الشَّاعِرُ قَدِيمًا" }));
  assert.deepEqual(spots.map((s) => s.doubt), [false, true, false]);
});

test("choices keep the punctuation around the word", () => {
  const l = line({ ocr_text: "قال (الشاعر)، نعم", text: "قال (الشاعر)، نعم" });
  const spot = spotsOf(l)[1];
  assert.deepEqual(choicesFor(l, spot), ["(الشاغر)،"]);
  assert.equal(withWord(l, spot, "(الشاغر)،"), "قال (الشاغر)، نعم");
  assert.deepEqual(choicesFor(l, spotsOf(l)[0]), []);
});

test("the cursor finds its word", () => {
  const spots = spotsOf(line());
  assert.equal(wordAt(spots, 0), 0);
  assert.equal(wordAt(spots, 4, 10), 1);
  assert.equal(wordAt(spots, 2, 6), null);
});
