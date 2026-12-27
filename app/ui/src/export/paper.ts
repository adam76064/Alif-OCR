// Lays the text out on sheets of paper, as a word processor does. The breaks can differ a little from those of Word.

import { digits, showNotes } from "../book/numbers.ts";
import type { Node } from "prosemirror-model";

export type Plan = {
  /** The parts that begin on a new page. */
  parts: HTMLElement[][];
  notes: Map<HTMLElement, Node>;
  title: string;
  running: boolean;
  numbers: boolean;
  /** The notes are counted anew on every page. */
  byPage: boolean;
  /** The first page has no title and number. */
  titled: boolean;
};

const make = (name: string, inside?: HTMLElement) => {
  const box = document.createElement("div");
  box.className = name;
  (inside ?? box).append(...(inside ? [box] : []));
  return box;
};

/** Fills `desk` with sheets. The rules for the sizes have to count for it already. */
export function layOut(desk: HTMLElement, { parts, notes, title, running, numbers, byPage, titled }: Plan) {
  desk.replaceChildren();
  let sheet: { body: HTMLElement; notes: HTMLElement; left: number };
  let pages = 0, count = 0;

  function begin() {
    const leaf = make("leaf", desk);
    pages++;
    if (byPage) count = 0;
    const plain = titled && pages === 1;
    if (running && !plain) make("running", leaf).textContent = title;
    const body = make("text", leaf);
    if (numbers && !plain) make("folio", leaf).textContent = digits(pages, title);
    sheet = { body, notes: make("notes", leaf), left: body.clientHeight };
  }

  /** Puts a block, or the lines of it that fit, on the sheet and goes on with the rest on the next one. */
  function put(block: HTMLElement) {
    sheet.body.append(block);
    const { height } = block.getBoundingClientRect();
    const style = getComputedStyle(block);
    const line = parseFloat(style.lineHeight);
    const top = parseFloat(style.paddingTop);
    const signs = [...block.querySelectorAll<HTMLElement>("sup.note")];
    const start = block.getBoundingClientRect().top;
    const under = signs.map((sign) => ({ sign, y: sign.getBoundingClientRect().top - start, ...measure(sign) }));
    const cuts = block.matches("p, h1, h2, h3");
    const lines = cuts ? Math.max(1, Math.round((height - top) / line)) : 1;
    const until = (k: number) => (k === lines ? height : top + k * line);
    const fits = (from: number, k: number) => {
      const [y0, y1] = [from ? until(from) : 0, until(k)];
      const mine = under.filter(({ y }) => y >= y0 - 1 && (y < y1 || k === lines));
      return y1 - y0 + mine.reduce((sum, n) => sum + n.height, 0) <= sheet.left + 0.5 ? mine : null;
    };
    let from = 0;
    while (from < lines) {
      let k = lines;
      while (k > from && !fits(from, k)) k--;
      const fresh = !sheet.body.querySelector(":scope > .piece, :scope > .whole");
      // One line alone at the foot or the top of a page looks bad.
      if (!fresh && k < lines && (k - from < 2 || block.matches("h1, h2, h3"))) k = from;
      else if (k === lines - 1 && k - from > 2) k--;
      if (k === from) {
        if (!fresh) {
          block.remove();
          begin();
          continue;
        }
        // Too large for any page: it is cut off.
        k = lines;
      }
      const [y0, y1] = [from ? until(from) : 0, until(k)];
      const piece = make(k === lines && !from ? "whole" : "piece", sheet.body);
      const copy = (k === lines ? block : block.cloneNode(true)) as HTMLElement;
      piece.append(copy);
      if (!piece.matches(".whole")) {
        piece.style.height = `${y1 - y0}px`;
        copy.style.marginTop = `${-y0}px`;
      }
      const here = fits(from, k) ?? under.filter(({ y }) => y >= y0 - 1 && (y < y1 || k === lines));
      sheet.left -= y1 - y0 + (k === lines ? parseFloat(style.marginBottom) : 0);
      for (const { sign, node, height } of here) {
        const text = sign.dataset.mark ?? `(${digits(++count, node.textContent || title)})`;
        // Every copy of the paragraph shows the number, whichever part of it is seen.
        const at = signs.indexOf(sign);
        for (const one of [block, ...sheet.body.querySelectorAll<HTMLElement>(".piece > *")]) {
          if (one === block || one === copy) one.querySelectorAll<HTMLElement>("sup.note")[at]?.setAttribute("data-n", text);
        }
        sheet.notes.append(showNotes([{ node, sign: text }]));
        sheet.left -= height;
      }
      from = k;
      if (from < lines) begin();
    }
  }

  function measure(sign: HTMLElement) {
    const node = notes.get(sign)!;
    const text = showNotes([{ node, sign: sign.dataset.mark ?? "(99)" }]);
    sheet.notes.append(text);
    const { height } = text.getBoundingClientRect();
    text.remove();
    return { node, height };
  }

  for (const part of parts) {
    begin();
    for (const block of part) {
      if (block.matches("hr")) begin();
      else put(block);
    }
  }
}
