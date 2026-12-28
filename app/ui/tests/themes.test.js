import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

// Works out the colours of every theme from style.css and measures how well text stands out.
const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
const block = (head) => {
  const at = css.indexOf(`${head} {`);
  assert.notEqual(at, -1, head);
  return Object.fromEntries([...css.slice(at, css.indexOf("\n}", at) + 1).split("}")[0].matchAll(/(--[\w-]+): ([^;]+);/g)].map((m) => [m[1], m[2]]));
};
const usual = block(":root");
const THEMES = ["light", "dark", "sepia", "contrast-light", "contrast-dark"];
const ACCENTS = ["lapis", "emerald", "burgundy", "teal", "plum"];

/** Splits at the commas outside of brackets. */
const parts = (text) => {
  let depth = 0;
  const found = [""];
  for (const c of text) {
    depth += c === "(" ? 1 : c === ")" ? -1 : 0;
    if (c === "," && !depth) found.push("");
    else found[found.length - 1] += c;
  }
  return found.map((part) => part.trim());
};
function colour(text, vars, dark) {
  const inner = () => parts(text.slice(text.indexOf("(") + 1, -1));
  if (text.startsWith("var(")) return colour(vars[inner()[0]], vars, dark);
  if (text.startsWith("light-dark(")) return colour(inner()[dark ? 1 : 0], vars, dark);
  if (text.startsWith("color-mix(")) {
    const [, first, second] = inner();
    const [, one, share] = first.match(/^(.*) (\d+)%$/);
    const [a, b] = [colour(one, vars, dark), colour(second, vars, dark)];
    return a.map((v, i) => (v * share + b[i] * (100 - share)) / 100);
  }
  const hex = text.match(/^#([\da-f]{3}|[\da-f]{6})$/)[1];
  return (hex.length === 3 ? [...hex].map((c) => c + c) : hex.match(/../g)).map((c) => parseInt(c, 16));
}
const light = (rgb) => {
  const [r, g, b] = rgb.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const contrast = (a, b) => {
  const [low, high] = [light(a), light(b)].sort((x, y) => x - y);
  return (high + 0.05) / (low + 0.05);
};

/** Text, and what it stands on. */
const PAIRS = [
  ...["ink", "soft", "main"].flatMap((text) => ["ground", "panel", "raised"].map((on) => [text, on])),
  ...["check", "good", "bad"].flatMap((text) => ["panel", "raised"].map((on) => [text, on])),
  ["ink", "tint"], ["main", "tint"], ["ink", "check-bg"], ["on-main", "main"], ["on-rail", "rail"], ["leaf-ink", "leaf"], ["leaf-mark", "leaf"],
];

for (const theme of THEMES)
  test(`text stands out in the theme ${theme}`, () => {
    const own = theme.startsWith("contrast");
    for (const accent of own ? ["lapis"] : ACCENTS) {
      const vars = { ...usual, ...(accent !== "lapis" && block(`:is(:root, .accents i)[data-accent="${accent}"]`)), ...(!["light", "dark"].includes(theme) && block(`:root[data-theme="${theme}"]`)) };
      const dark = theme.endsWith("dark");
      const of = (name) => colour(vars[`--${name}`], vars, dark);
      for (const [text, on] of PAIRS) {
        const found = contrast(of(text), of(on));
        assert.ok(found >= (own ? 7 : 4.5), `${text} on ${on} with ${accent}: ${found.toFixed(2)}`);
      }
    }
  });

test("every theme and accent that can be chosen has its colours", () => {
  const options = readFileSync(new URL("../src/options.ts", import.meta.url), "utf8");
  const names = (list) => [...options.match(new RegExp(`${list}: .*?= (.*);`))[1].matchAll(/\["([\w-]+)"/g)].map((m) => m[1]);
  assert.deepEqual(names("THEMES"), ["system", ...THEMES]);
  assert.deepEqual(names("ACCENTS"), ACCENTS);
});
