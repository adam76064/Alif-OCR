/** Pages from and to, counted from 1 through all files. */
export type Range = [number, number];

/** Reads pages as people write them: "5-120", "3, 7, 10-20", also with Arabic digits. Nothing means all pages.
    Returns null when it cannot be read. */
export function readPages(text: string): Range[] | null {
  const plain = text
    .replace(/[٠-٩]/g, (d) => String(d.charCodeAt(0) - 0x660))
    .replace(/[۰-۹]/g, (d) => String(d.charCodeAt(0) - 0x6f0))
    .replace(/[\u200e\u200f\u2066-\u2069]/g, "")
    .trim();
  if (!plain) return [];
  const ranges: Range[] = [];
  for (const part of plain.split(/\s*[,،;؛]\s*|\s+(?![-–—])(?<![-–—]\s*)/)) {
    if (!part) continue;
    const found = part.match(/^(\d{1,6})(?:\s*[-–—]\s*(\d{1,6}))?$/);
    if (!found) return null;
    const ends = [Number(found[1]), Number(found[2] ?? found[1])].sort((a, b) => a - b) as Range;
    if (ends[0] < 1) return null;
    ranges.push(ends);
  }
  return ranges;
}

/** Whether some of these pages are there. */
export const anyThere = (ranges: Range[], total: number) => !ranges.length || ranges.some(([from]) => from <= total);

/** The pages a person wrote down, by their ids. `null` when it cannot be read or none of them is there. */
export function pagesIn(text: string, ids: number[]): number[] | null {
  const ranges = readPages(text);
  if (!ranges || !anyThere(ranges, ids.length)) return null;
  return ids.filter((_, i) => ranges.some(([from, to]) => from <= i + 1 && i + 1 <= to));
}

/** The other way round: some pages as people write them. */
export function rangesOf(pages: number[], ids: number[]): string {
  const places = ids.flatMap((id, i) => (pages.includes(id) ? [i + 1] : []));
  const ranges: Range[] = [];
  for (const place of places) {
    const last = ranges.at(-1);
    if (last && last[1] === place - 1) last[1] = place;
    else ranges.push([place, place]);
  }
  return ranges.map(([from, to]) => (from === to ? `${from}` : `${from}-${to}`)).join(", ");
}
