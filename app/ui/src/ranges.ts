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
