// What the editor counts by itself: footnotes and numbered lists. The text of the notes is shown under their paragraph.

import type { Node } from "prosemirror-model";
import { Plugin, type EditorState, type Transaction } from "prosemirror-state";
import { Decoration, DecorationSet } from "prosemirror-view";

const ARABIC = /[\u0600-\u06ff]/;
/** A number in the digits of the text around it. */
export const digits = (n: number, like: string) => (ARABIC.test(like) ? String(n).replace(/\d/g, (d) => String.fromCharCode(0x660 + Number(d))) : String(n));

export type Counted = { pos: number; node: Node; sign: string };

/** The footnotes with the numbers they have. They are counted anew on every page when `byPage` is set. */
export function countNotes(doc: Node, byPage: boolean): Counted[] {
  const out: Counted[] = [];
  let n = 0;
  doc.descendants((node, pos, parent) => {
    if (byPage && (node.type.name === "page" || node.attrs.starts)) n = 0;
    if (node.type.name !== "note") return;
    // Notes with a mark of their own are not counted.
    if (!node.attrs.mark) n++;
    out.push({ pos, node, sign: node.attrs.mark ?? `(${digits(n, node.textContent || parent!.textContent)})` });
    return false;
  });
  return out;
}

function decorate(doc: Node, byPage: boolean): DecorationSet {
  const all: Decoration[] = [];
  const under = new Map<number, Counted[]>();
  for (const note of countNotes(doc, byPage)) {
    all.push(Decoration.node(note.pos, note.pos + note.node.nodeSize, { "data-n": note.sign }));
    const $pos = doc.resolve(note.pos);
    // Under the whole table or verse, as nothing can stand between their parts.
    const end = $pos.after(1);
    under.set(end, [...(under.get(end) ?? []), note]);
  }
  for (const [end, notes] of under) {
    const key = notes.map((n) => n.sign + JSON.stringify(n.node.content.toJSON())).join();
    all.push(Decoration.widget(end, () => showNotes(notes), { side: -1, key, stopEvent: () => false, ignoreSelection: true }));
  }
  let count = 0;
  doc.forEach((node, pos) => {
    count = node.attrs.list === "number" ? count + 1 : 0;
    if (count) all.push(Decoration.node(pos, pos + node.nodeSize, { "data-n": `${digits(count, node.textContent)}.` }));
  });
  return DecorationSet.create(doc, all);
}

/** The text of notes, as it stands under the text. */
export function showNotes(notes: { node: Node; sign: string }[]): HTMLElement {
  const box = document.createElement("div");
  box.className = "under";
  box.contentEditable = "false";
  notes.forEach(({ node, sign }, i) => {
    const line = document.createElement("p");
    line.className = "note";
    line.dir = "auto";
    line.dataset.at = String(i);
    line.textContent = `${sign} ${node.textBetween(0, node.content.size, "", (n) => (n.type.name === "break" ? " " : ""))}`;
    box.append(line);
  });
  return box;
}

/** Whether what was changed can change the numbers. Typing in a paragraph cannot. */
function touches({ mapping, docs, doc }: Transaction): boolean {
  let found = false;
  mapping.maps.forEach((map, i) => {
    const look = (inside: Node, from: number, to: number) =>
      inside.nodesBetween(from, to, (node, pos) => {
        const whole = from <= pos || to >= pos + node.nodeSize;
        if (["note", "page"].includes(node.type.name) || (whole && node.isBlock)) found = true;
        return !found;
      });
    map.forEach((from, to, newFrom, newTo) => {
      look(docs[i], from, to);
      look(docs[i + 1] ?? doc, newFrom, newTo);
    });
  });
  return found;
}

export function numbers(byPage: () => boolean): Plugin<DecorationSet> {
  const plugin: Plugin<DecorationSet> = new Plugin({
    state: {
      init: (_, { doc }) => decorate(doc, byPage()),
      apply: (tr, old) => {
        if (tr.getMeta("count") || (tr.docChanged && touches(tr))) return decorate(tr.doc, byPage());
        return tr.docChanged ? old.map(tr.mapping, tr.doc) : old;
      },
    },
    props: { decorations: (state: EditorState) => plugin.getState(state) },
  });
  return plugin;
}
