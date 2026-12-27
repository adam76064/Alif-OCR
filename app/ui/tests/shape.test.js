import assert from "node:assert/strict";
import { test } from "node:test";
import { followTilt, partSize, pull, straightSize, WHOLE } from "../src/pages/shape.ts";

const shape = { turn: 0, part: [0, 1], part_turn: 0, tilt: 0, crop: WHOLE };
const near = (a, b, by = 1e-9) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < by, `${a} is not ${b}`));

test("a turned scan and a part of it have the right size", () => {
  near(partSize([300, 200], shape), [300, 200]);
  near(partSize([300, 200], { ...shape, turn: 1 }), [200, 300]);
  near(partSize([300, 200], { ...shape, part: [0.5, 1] }), [150, 200]);
  near(partSize([300, 200], { ...shape, part: [0.5, 1], part_turn: 3 }), [200, 150]);
});

test("a page gets more room when it is straightened", () => {
  near(straightSize([300, 200], 0), [300, 200]);
  near(straightSize([300, 200], 90), [200, 300], 1e-6);
});

test("a frame stays on the same part of the page", () => {
  assert.equal(followTilt(WHOLE, [300, 200], 0, 5), WHOLE);
  const there = followTilt([0.6, 0.6, 0.8, 0.8], [1000, 1000], 0, 5);
  // Lines that go down to the right are lifted there.
  assert.ok((there[1] + there[3]) / 2 < 0.7);
  near(followTilt(there, [1000, 1000], 5, 0), [0.6, 0.6, 0.8, 0.8]);
});

test("a frame never closes or leaves the page", () => {
  near(pull(WHOLE, "tl", 2, -1), [0.95, 0, 1, 1]);
  near(pull([0.2, 0.2, 0.8, 0.8], "r", 0, 0.5), [0.2, 0.2, 0.25, 0.8]);
});
