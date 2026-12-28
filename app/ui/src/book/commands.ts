// What the person can do to the text of the book.

import { chainCommands, createParagraphNear, deleteSelection, exitCode, joinBackward, liftEmptyBlock, newlineInCode, selectNodeBackward, splitBlockAs, toggleMark } from "prosemirror-commands";
import { Fragment, type Node } from "prosemirror-model";
import { NodeSelection, Selection, TextSelection, type Command, type EditorState } from "prosemirror-state";
import { findTable, isInTable } from "prosemirror-tables";
import { schema, TITLES, type Description } from "./schema.ts";

const { paragraph, verse, half, table, table_row, table_cell, page_break, note, picture } = schema.nodes;

/** The paragraphs and verses that are chosen, with their places. */
function chosen(state: EditorState): { node: Node; pos: number }[] {
  const out: { node: Node; pos: number }[] = [];
  for (const { $from, $to } of state.selection.ranges) {
    state.doc.nodesBetween($from.pos, $to.pos, (node, pos) => {
      if (node.type === paragraph || node.type === verse) out.push({ node, pos });
      return node.type !== paragraph && node.type !== verse;
    });
  }
  return out;
}

const SIGN = /\s*(\*+|…|\.{2,})\s*/;

/** Two halves from a paragraph: parted by a line break or by stars, or else everything in the first one. */
function toVerse(node: Node): Node {
  let from = node.content.size, to = from;
  node.forEach((child, pos) => {
    if (from < node.content.size) return;
    const sign = child.isText ? child.text!.match(SIGN) : null;
    if (child.type.name === "break") [from, to] = [pos, pos + 1];
    else if (sign && sign.index! > 0) [from, to] = [pos + sign.index!, pos + sign.index! + sign[0].length];
  });
  return verse.create({ starts: node.attrs.starts }, [half.create(null, node.content.cut(0, from)), half.create(null, node.content.cut(to))]);
}

function toParagraph(node: Node, style: string): Node {
  const [first, second] = [node.child(0).content, node.child(1).content];
  return paragraph.create({ style, starts: node.attrs.starts }, first.size && second.size ? first.append(Fragment.from(schema.text(" "))).append(second) : first.append(second));
}

export const setStyle = (style: string): Command => (state, dispatch) => {
  const all = chosen(state);
  // There are no verses in the cells of a table.
  if (!all.length || (style === "verse" && isInTable(state))) return false;
  if (!dispatch) return true;
  const { tr } = state;
  for (const { node, pos } of all) {
    const at = tr.mapping.map(pos);
    if (style === "verse") {
      if (node.type !== verse) tr.replaceWith(at, at + node.nodeSize, toVerse(node));
    } else if (node.type === verse) tr.replaceWith(at, at + node.nodeSize, toParagraph(node, style));
    else tr.setNodeMarkup(at, null, { ...node.attrs, style, list: style === "body" ? node.attrs.list : null });
  }
  if (tr.mapping.maps.length && !tr.selection.eq(state.selection)) tr.setSelection(Selection.near(tr.doc.resolve(Math.min(all[0].pos + 2, tr.doc.content.size))));
  dispatch(tr.scrollIntoView());
  return true;
};

const setAttr = (name: "align" | "list", value: string, only: (node: Node) => boolean = () => true): Command => (state, dispatch) => {
  const all = chosen(state).filter(({ node }) => node.type === paragraph && only(node));
  if (!all.length) return false;
  // Asked for again, it goes away.
  const off = all.every(({ node }) => node.attrs[name] === value);
  if (dispatch) dispatch(all.reduce((tr, { node, pos }) => tr.setNodeMarkup(pos, null, { ...node.attrs, [name]: off ? null : value }), state.tr));
  return true;
};
export const setAlign = (value: string) => setAttr("align", value);
export const setList = (value: string): Command => (state, dispatch) => (isInTable(state) ? false : setAttr("list", value, (node) => !TITLES.includes(node.attrs.style))(state, dispatch));

export const mark = (name: "bold" | "italic" | "underline") => toggleMark(schema.marks[name]);

/** Gives the chosen words a colour, a size or a font, or takes it away. */
export const setMark = (name: "color" | "size" | "font", value: string | number | null): Command => (state, dispatch) => {
  const type = schema.marks[name];
  const { empty, ranges, $from } = state.selection;
  if (!dispatch) return $from.parent.inlineContent || !empty;
  const { tr } = state;
  const made = value === null ? null : type.create({ [name]: value });
  if (empty) made ? tr.addStoredMark(made) : tr.removeStoredMark(type);
  else for (const { $from, $to } of ranges) made ? tr.addMark($from.pos, $to.pos, made) : tr.removeMark($from.pos, $to.pos, type);
  dispatch(tr);
  return true;
};

export const plainWords: Command = (state, dispatch) => {
  const { tr } = state;
  for (const { $from, $to } of state.selection.ranges) tr.removeMark($from.pos, $to.pos);
  if (dispatch) dispatch(tr.setStoredMarks([]));
  return true;
};

/** The top block after which something new is put. */
const after = (state: EditorState) => state.selection.$to.after(1);

export const addTable = (rows = 3, cols = 3): Command => (state, dispatch) => {
  if (isInTable(state) || !state.selection.$to.depth) return false;
  if (!dispatch) return true;
  const row = () => table_row.create(null, Array.from({ length: cols }, () => table_cell.create(null, paragraph.create())));
  const rtl = getComputedStyle(document.documentElement).direction === "rtl" || /[\u0600-\u06ff]/.test(state.doc.textBetween(0, Math.min(2000, state.doc.content.size)));
  const at = after(state);
  const tr = state.tr.insert(at, [table.create({ rtl }, Array.from({ length: rows }, row)), ...(at === state.doc.content.size ? [paragraph.create()] : [])]);
  dispatch(tr.setSelection(TextSelection.near(tr.doc.resolve(at + 4))).scrollIntoView());
  return true;
};

/** A new footnote after the chosen words. */
export const addNote: Command = (state, dispatch) => {
  const { $to } = state.selection;
  if (!$to.parent.inlineContent || $to.parent.type === note) return false;
  if (dispatch) {
    const tr = state.tr.insert($to.pos, note.create());
    dispatch(tr.setSelection(NodeSelection.create(tr.doc, $to.pos)).scrollIntoView());
  }
  return true;
};

export const addPageBreak: Command = (state, dispatch) => {
  const { $from } = state.selection;
  if (!$from.depth || isInTable(state)) return false;
  if (!dispatch) return true;
  const { tr } = state;
  // In the middle of a paragraph, the rest of it goes to the new page.
  const inside = $from.parent.type === paragraph && $from.parentOffset > 0;
  let at = $from.before(1);
  if (inside && $from.parentOffset < $from.parent.content.size) {
    tr.split($from.pos, 1, [{ type: paragraph, attrs: { ...$from.parent.attrs, starts: null } }]);
    at = $from.pos + 1;
  } else if (inside) at = $from.after(1);
  tr.insert(at, at === tr.doc.content.size ? [page_break.create(), paragraph.create()] : page_break.create());
  if (inside) tr.setSelection(Selection.near(tr.doc.resolve(Math.min(at + 2, tr.doc.content.size))));
  dispatch(tr.scrollIntoView());
  return true;
};

export const addBreak: Command = chainCommands(exitCode, (state, dispatch) => {
  if (!state.selection.$from.parent.inlineContent) return false;
  dispatch?.(state.tr.replaceSelectionWith(schema.nodes.break.create()).scrollIntoView());
  return true;
});

/** How much of the paper a picture takes, from 0 to 1. */
export const setWidth = (pos: number, width: number): Command => (state, dispatch) => {
  const tr = state.tr.setNodeAttribute(pos, "width", width);
  dispatch?.(tr.setSelection(NodeSelection.create(tr.doc, pos)));
  return true;
};

/** Changes the table the cursor is in: its direction, or whether its first row is a header. */
export const setTable = (name: "rtl" | "header", value: boolean): Command => (state, dispatch) => {
  const found = findTable(state.selection.$from);
  if (!found) return false;
  dispatch?.(state.tr.setNodeAttribute(found.pos, name, value));
  return true;
};

/** Every picture in the text that was made from this line of a page, as one can be there twice. */
export function sameLine(doc: Node, line: number): number[] {
  const out: number[] = [];
  doc.forEach((node, pos) => void (node.type === picture && node.attrs.line === line && out.push(pos)));
  return out;
}

/** Says what the picture at a place shows. */
export const describe = (pos: number, description: Description | null): Command => (state, dispatch) => {
  const { line } = state.doc.nodeAt(pos)!.attrs;
  const all = line === null ? [pos] : sameLine(state.doc, line);
  dispatch?.(all.reduce((tr, at) => tr.setNodeAttribute(at, "description", description), state.tr));
  return true;
};

/** Takes away the thing that begins at a place: a picture or the mark of a footnote. */
export const removeAt = (pos: number): Command => (state, dispatch) => {
  const node = state.doc.nodeAt(pos);
  if (!node) return false;
  if (!dispatch) return true;
  const { tr } = state;
  // The book needs something to write in.
  if (state.doc.childCount === 1 && node === state.doc.firstChild) tr.replaceWith(pos, pos + node.nodeSize, paragraph.create());
  else tr.delete(pos, pos + node.nodeSize);
  dispatch(tr.setSelection(Selection.near(tr.doc.resolve(Math.min(pos, tr.doc.content.size)))));
  return true;
};

// ---- keys

/** From the first half to the second, and from there to a new verse. */
const enterInVerse: Command = (state, dispatch) => {
  const { $from } = state.selection;
  if ($from.parent.type !== half) return false;
  if (!dispatch) return true;
  const { tr } = state;
  if ($from.index($from.depth - 1) === 0) tr.setSelection(TextSelection.create(state.doc, $from.after() + 1));
  else {
    const end = $from.after($from.depth - 1);
    // An empty verse is the end of the poem.
    const empty = !$from.node($from.depth - 1).textContent;
    if (empty) tr.replaceWith($from.before($from.depth - 1), end, paragraph.create());
    else tr.insert(end, verse.create(null, [half.create(), half.create()]));
    tr.setSelection(TextSelection.near(tr.doc.resolve(empty ? $from.before($from.depth - 1) + 1 : end + 2)));
  }
  dispatch(tr.scrollIntoView());
  return true;
};

const leaveList: Command = (state, dispatch) => {
  const { $from, empty } = state.selection;
  if (!empty || !$from.parent.attrs.list || $from.parentOffset > 0) return false;
  dispatch?.(state.tr.setNodeAttribute($from.before(), "list", null));
  return true;
};
const leaveEmptyList: Command = (state, dispatch) => (state.selection.$from.parent.content.size ? false : leaveList(state, dispatch));

/** The new paragraph is no beginning of a page, and after a heading comes plain text. */
const split = splitBlockAs((node, atEnd) => {
  if (node.type !== paragraph) return null;
  const { style } = node.attrs;
  return { type: paragraph, attrs: { ...node.attrs, starts: null, ...(atEnd && TITLES.includes(style) && { style: "body", align: null }) } };
});

export const enter = chainCommands(enterInVerse, leaveEmptyList, newlineInCode, createParagraphNear, liftEmptyBlock, split);

/** At the beginning of an empty verse, it goes away. */
const removeVerse: Command = (state, dispatch) => {
  const { $from, empty } = state.selection;
  if (!empty || $from.parent.type !== half || $from.parentOffset > 0) return false;
  const at = $from.depth - 1;
  if (!dispatch) return true;
  if ($from.index(at) === 1) dispatch(state.tr.setSelection(TextSelection.create(state.doc, $from.before() - 1)));
  else {
    const tr = state.tr.replaceWith($from.before(at), $from.after(at), toParagraph($from.node(at), "body"));
    dispatch(tr.setSelection(TextSelection.near(tr.doc.resolve($from.before(at) + 1))).scrollIntoView());
  }
  return true;
};

export const backspace = chainCommands(deleteSelection, removeVerse, leaveList, joinBackward, selectNodeBackward);
