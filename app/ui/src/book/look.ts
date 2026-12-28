// How the book looks, as style rules for the editor and for the preview before saving.

export type StyleLook = { font: string | null; size: number; gap: number; align: string; color: string | null; bold: boolean; italic: boolean; after: number };
export type Paper = { size: string; margin: number; running: boolean; numbers: boolean; notes_by_page: boolean };
export type StyleName = "body" | "heading1" | "heading2" | "heading3" | "quote" | "verse" | "note" | "caption";
export type Look = { styles: Record<StyleName, StyleLook>; paper: Paper };

/** Widths and heights in centimetres. */
export const PAPERS: Record<string, [number, number]> = { A4: [21, 29.7], A5: [14.8, 21], B5: [17.6, 25] };
export const CM = 96 / 2.54;

const heights = new Map<string, number>();
/** How high a line of a font is by itself, for letters of a size of 1. */
function lineOf(font: string): number {
  if (!heights.has(font)) {
    const probe = document.createElement("div");
    probe.style.cssText = `position: absolute; visibility: hidden; font: 100px/normal ${quoted(font)}`;
    probe.textContent = "نص";
    document.body.append(probe);
    heights.set(font, probe.offsetHeight / 100 || 1.5);
    probe.remove();
  }
  return heights.get(font)!;
}

const quoted = (font: string) => `${JSON.stringify(font.replace(/[<>{}]/g, ""))}, "Amiri", serif`;

/** The rules for everything inside `scope`. The sizes there are multiplied by `--s`. */
export function rules({ styles, paper }: Look, font: string, scope: string): string {
  const one = (name: string, look: StyleLook) => {
    const own = look.font ?? styles.body.font ?? font;
    return `${scope} .${name} { font-family: ${quoted(own)}; font-size: calc(${look.size}pt * var(--s)); line-height: ${(look.gap * lineOf(own)).toFixed(3)};
      text-align: ${look.align}; color: ${look.color ? `color-mix(in srgb, ${look.color} var(--keep), #fff)` : "var(--leaf-ink)"}; font-weight: ${look.bold ? 700 : 400}; font-style: ${look.italic ? "italic" : "normal"};
      margin-block: 0 calc(${look.after}pt * var(--s)); }`;
  };
  return [
    `${scope} { --margin: calc(${paper.margin}cm * var(--s)); --width: calc(${(PAPERS[paper.size] ?? PAPERS.A4)[0]}cm * var(--s)); --height: calc(${(PAPERS[paper.size] ?? PAPERS.A4)[1]}cm * var(--s)); }`,
    ...Object.entries(styles).map(([name, look]) => one(name, look)),
    `${scope} :is(.heading1, .heading2, .heading3) { padding-block-start: calc(12pt * var(--s)); }`,
  ].join("\n");
}
