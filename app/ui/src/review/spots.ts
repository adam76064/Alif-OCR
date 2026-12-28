// Which word of the text stands where on the page, and which words are in doubt.

export type Box = { x0: number; y0: number; x1: number; y1: number };
export type Guess = { word: string; instead: string[] };
export type Line = {
  id: number;
  bbox: Box;
  ocr_text: string;
  text: string;
  confidence: number;
  doubts: number[];
  guesses: Guess[];
  role: string;
  starts_paragraph: boolean;
  align: string | null;
  bold: boolean;
  reviewed: boolean;
  vowelled: boolean;
  cell: { table: number; row: number; col: number; rows: number; cols: number } | null;
  better: { id: number; width: number; height: number } | null;
  /** What a picture shows, for people who cannot see it. */
  description: { text: string; decoration: boolean } | null;
  /** Where each word of `ocr_text` begins and ends across the page. Empty when nobody knows. */
  words: [number, number][];
};

/** A word of the text as it is now. */
export type Spot = {
  text: string;
  /** Its place in the text. */
  start: number;
  end: number;
  /** Which word of what was read it is, if that word was not changed. */
  read: number | null;
  doubt: boolean;
  /** Where it begins and ends across the page. */
  across: [number, number];
};

const MARKS = /[\u064B-\u0652\u0670]/g;
const isRtl = (text: string) => !/^[^\p{L}]*[\p{Script=Latin}\p{Script=Greek}\p{Script=Cyrillic}]/u.test(text);

/** A word without its tashkeel when the app added some: that does not settle a doubt about the letters. */
export const asRead = (line: Pick<Line, "vowelled">, word: string) => (line.vowelled ? word.replace(MARKS, "") : word);

/** The words of a line, each with its place on the page. Words typed by hand get the place of those they replaced. */
export function spotsOf(line: Line): Spot[] {
  const read = line.ocr_text.match(/\S+/g) ?? [];
  const now = [...line.text.matchAll(/\S+/g)].map((m) => ({ text: m[0], start: m.index, end: m.index + m[0].length }));
  const same = pairs(read.map((r) => asRead(line, r)), now.map((n) => asRead(line, n.text)));
  const places = line.words.length === read.length ? line.words : spread(read, [line.bbox.x0, line.bbox.x1], isRtl(line.ocr_text));
  const spots = now.map((n, k): Spot => {
    const at = same[k];
    return { ...n, read: at, doubt: at !== null && !line.reviewed && line.doubts.includes(at), across: at === null ? [0, 0] : places[at] };
  });
  placeChanged(spots, places, line);
  return spots;
}

/** For every word of the text the word that was read there, or null. Each is looked for after the one before. */
function pairs(read: string[], now: string[]): (number | null)[] {
  const out: (number | null)[] = now.map(() => null);
  let from = 0;
  read.forEach((word, i) => {
    const at = now.findIndex((n, k) => k >= from && n === word);
    if (at < 0) return;
    out[at] = i;
    from = at + 1;
  });
  return out;
}

/** Gives the changed words the room between their neighbours that were not changed. */
function placeChanged(spots: Spot[], places: [number, number][], line: Line) {
  const rtl = isRtl(line.text || line.ocr_text);
  for (let k = 0; k < spots.length; k++) {
    if (spots[k].read !== null) continue;
    let end = k;
    while (end < spots.length && spots[end].read === null) end++;
    const before = k ? spots[k - 1].read! : -1;
    const after = end < spots.length ? spots[end].read! : places.length;
    const free = places.slice(before + 1, after);
    const changed = spots.slice(k, end);
    const room: [number, number] = free.length
      ? [Math.min(...free.map((p) => p[0])), Math.max(...free.map((p) => p[1]))]
      : gap(places[before], places[after], line.bbox, rtl);
    const parts = free.length === changed.length ? free : spread(changed.map((s) => s.text), room, rtl);
    changed.forEach((s, i) => (s.across = parts[i]));
    k = end;
  }
}

/** The room between two words, where nothing was read. */
function gap(before: [number, number] | undefined, after: [number, number] | undefined, { x0, x1 }: Box, rtl: boolean): [number, number] {
  const from = before ? before[rtl ? 0 : 1] : rtl ? x1 : x0;
  const to = after ? after[rtl ? 1 : 0] : rtl ? x0 : x1;
  return [Math.min(from, to), Math.max(from, to)];
}

/** Shares some room among words by their length. */
function spread(words: string[], [x0, x1]: [number, number], rtl: boolean): [number, number][] {
  const length = (w: string) => w.replace(/\p{M}/gu, "").length || 1;
  const all = words.reduce((sum, w) => sum + length(w) + 1, -1);
  let done = 0;
  return words.map((w) => {
    const ends = [done, done + length(w)].map((n) => ((x1 - x0) * n) / all);
    done += length(w) + 1;
    return rtl ? [x1 - ends[1], x1 - ends[0]] : [x0 + ends[0], x0 + ends[1]];
  });
}

/** What a doubtful word may be instead, as whole words with the punctuation around them. */
export function choicesFor(line: Line, spot: Spot): string[] {
  if (!spot.doubt) return [];
  const word = asRead(line, spot.text);
  const guess = line.guesses.find((g) => word.includes(asRead(line, g.word)));
  return (guess?.instead ?? []).map((other) => word.replace(asRead(line, guess!.word), () => other));
}

/** The text of a line with another word in the place of one. */
export const withWord = (line: Line, spot: Spot, word: string) => line.text.slice(0, spot.start) + word + line.text.slice(spot.end);

/** The word the cursor is in, or touches. */
export function wordAt(spots: Spot[], from: number, to = from): number | null {
  const at = spots.findIndex((s) => s.start <= from && to <= s.end);
  return at < 0 ? null : at;
}

/** A picture in the page has no text of its own. One that is left out of the saved files counts as a page header; an empty line there was added by hand. */
export const isPicture = (line: Line) =>
  !line.text && !line.ocr_text && !line.cell && (line.role === "figure" || (line.role === "header" && !line.reviewed));
export const inTable = (line?: Line | null) => line?.role === "table" && Boolean(line.cell);

/** The box around some lines. */
export function around(lines: Line[]): Box {
  const all = lines.map((l) => l.bbox);
  return {
    x0: Math.min(...all.map((b) => b.x0)),
    y0: Math.min(...all.map((b) => b.y0)),
    x1: Math.max(...all.map((b) => b.x1)),
    y1: Math.max(...all.map((b) => b.y1)),
  };
}
