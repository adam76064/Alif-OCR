// What a right click on the text of the book offers, by what was clicked.

import ArrowDown from "@lucide/svelte/icons/arrow-down";
import ArrowUp from "@lucide/svelte/icons/arrow-up";
import AlignCenter from "@lucide/svelte/icons/text-align-center";
import AlignEnd from "@lucide/svelte/icons/text-align-end";
import AlignJustify from "@lucide/svelte/icons/text-align-justify";
import AlignStart from "@lucide/svelte/icons/text-align-start";
import Bold from "@lucide/svelte/icons/bold";
import ChevronLeft from "@lucide/svelte/icons/chevron-left";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import ClipboardPaste from "@lucide/svelte/icons/clipboard-paste";
import Combine from "@lucide/svelte/icons/combine";
import Copy from "@lucide/svelte/icons/copy";
import FileImage from "@lucide/svelte/icons/file-image";
import Italic from "@lucide/svelte/icons/italic";
import List from "@lucide/svelte/icons/list";
import ListOrdered from "@lucide/svelte/icons/list-ordered";
import MoveHorizontal from "@lucide/svelte/icons/move-horizontal";
import Pilcrow from "@lucide/svelte/icons/pilcrow";
import RemoveFormatting from "@lucide/svelte/icons/remove-formatting";
import ScanEye from "@lucide/svelte/icons/scan-eye";
import ScanText from "@lucide/svelte/icons/scan-text";
import Scissors from "@lucide/svelte/icons/scissors";
import Search from "@lucide/svelte/icons/search";
import SquareSplitHorizontal from "@lucide/svelte/icons/square-split-horizontal";
import Superscript from "@lucide/svelte/icons/superscript";
import Trash2 from "@lucide/svelte/icons/trash-2";
import Type from "@lucide/svelte/icons/type";
import Underline from "@lucide/svelte/icons/underline";
import Undo2 from "@lucide/svelte/icons/undo-2";
import type { Node } from "prosemirror-model";
import { NodeSelection, TextSelection, type Command } from "prosemirror-state";
import { addColumnAfter, addColumnBefore, addRowAfter, addRowBefore, deleteColumn, deleteRow, deleteTable, findTable, mergeCells, splitCell } from "prosemirror-tables";
import type { EditorView } from "prosemirror-view";
import type { Component } from "svelte";
import { w } from "../app.svelte.ts";
import { searchPicture } from "../review/edit.ts";
import { addNote, mark, plainWords, removeAt, setAlign, setList, setStyle, setTable, setWidth } from "./commands.ts";
import { can, nodeAt, run } from "./editor.ts";
import { describeAt, paste, pastePlain, pictureAsPrinted, pictureFromFile, toClipboard, toItsPage } from "./pictures.ts";
import { schema, STYLES } from "./schema.ts";
import { b, editor, type Item } from "./state.svelte.ts";

/** An item that does something to the text, and is off where that cannot be done. */
const does = (name: string, command: Command, icon?: Component, more: Partial<Item> = {}): Item => ({ name, icon, off: !can(command), run: () => run(command), ...more });
/** Those of which one is chosen. */
const one = (on: boolean): Partial<Item> => ({ on, one: true });

function textItems(): (Item | null)[] {
  const here = b.here!;
  const nothing = editor.view!.state.selection.empty;
  return [
    { name: w("cut"), icon: Scissors, keys: "Ctrl X", off: nothing, run: () => toClipboard("cut") },
    { name: w("copy"), icon: Copy, keys: "Ctrl C", off: nothing, run: () => toClipboard("copy") },
    { name: w("paste"), icon: ClipboardPaste, keys: "Ctrl V", run: paste },
    { name: w("pastePlain"), keys: "Ctrl Shift V", run: pastePlain },
    null,
    does(w("bold"), mark("bold"), Bold, { keys: "Ctrl B", on: !!here.marks.bold }),
    does(w("italic"), mark("italic"), Italic, { keys: "Ctrl I", on: !!here.marks.italic }),
    does(w("underline"), mark("underline"), Underline, { keys: "Ctrl U", on: !!here.marks.underline }),
    null,
    { name: w("paragraphStyle"), icon: Pilcrow, items: STYLES.map(([style, name]) => does(w(name), setStyle(style), undefined, one(here.style === style))) },
    {
      name: w("alignment"),
      icon: AlignStart,
      items: ([["start", "alignStart", AlignStart], ["center", "alignCenter", AlignCenter], ["end", "alignEnd", AlignEnd], ["justify", "alignJustify", AlignJustify]] as const).map(
        ([value, name, icon]) => does(w(name), setAlign(value), icon, one(here.align === value)),
      ),
    },
    {
      name: w("list"),
      icon: List,
      items: [does(w("bulletList"), setList("bullet"), List, { on: here.list === "bullet" }), does(w("numberList"), setList("number"), ListOrdered, { on: here.list === "number" })],
    },
    null,
    does(w("addNote"), addNote, Superscript, { keys: "Ctrl Alt F" }),
    does(w("plainWords"), plainWords, RemoveFormatting, { off: nothing }),
  ];
}

function tableItems(): (Item | null)[] {
  const { rtl, header } = findTable(editor.view!.state.selection.$from)!.node.attrs;
  const [right, left] = rtl ? [addColumnBefore, addColumnAfter] : [addColumnAfter, addColumnBefore];
  return [
    does(w("rowAbove"), addRowBefore, ArrowUp),
    does(w("rowBelow"), addRowAfter, ArrowDown),
    does(w("columnRight"), right, ChevronRight),
    does(w("columnLeft"), left, ChevronLeft),
    null,
    does(w("removeRow"), deleteRow),
    does(w("removeColumn"), deleteColumn),
    null,
    does(w("mergeCells"), mergeCells, Combine),
    does(w("splitCell"), splitCell, SquareSplitHorizontal),
    null,
    does(w("headerRow"), setTable("header", !header), undefined, { on: header }),
    { name: w("tableDirection"), icon: MoveHorizontal, items: [does(w("tableRight"), setTable("rtl", true), undefined, one(rtl)), does(w("tableLeft"), setTable("rtl", false), undefined, one(!rtl))] },
    null,
    { name: w("styleBody"), icon: Type, items: textItems() },
    does(w("removeTable"), deleteTable, Trash2, { bad: true }),
  ];
}

const WIDTHS = [[0.25, "widthSmall"], [0.45, "widthMedium"], [0.7, "widthLarge"], [1, "widthWhole"]] as const;

function pictureItems(node: Node, pos: number): (Item | null)[] {
  // Pictures from another book, or from before the app knew their lines, stay as they are.
  const lost = node.attrs.line === null;
  return [
    { name: w("describe"), icon: ScanEye, run: () => describeAt(pos) },
    { name: w("pictureWidth"), icon: MoveHorizontal, items: WIDTHS.map(([width, name]) => does(w(name), setWidth(pos, width), undefined, one(Math.abs(node.attrs.width - width) < 0.005))) },
    null,
    { name: w("pictureSearch"), icon: Search, off: lost, run: () => toItsPage(node).then(() => searchPicture(node.attrs.line)) },
    { name: w("pictureFile"), icon: FileImage, off: lost, run: () => pictureFromFile(node) },
    { name: w("pictureAsPrinted"), icon: Undo2, off: lost || !node.attrs.better, run: () => pictureAsPrinted(node) },
    { name: w("pictureOnPage"), icon: ScanText, run: () => toItsPage(node) },
    null,
    does(w("pictureRemove"), removeAt(pos), Trash2, { bad: true }),
  ];
}

const noteItems = (pos: number): Item[] => [
  { name: w("noteEdit"), icon: Superscript, run: () => run((state, dispatch) => (dispatch?.(state.tr.setSelection(NodeSelection.create(state.doc, pos))), true)) },
  does(w("noteRemove"), removeAt(pos), Trash2, { bad: true }),
];

/** Opens the menu of what stands at a place in the text, or of the text at the cursor. */
function open(view: EditorView, pos: number | null, x: number, y: number, byKey: boolean) {
  const node = pos === null ? null : view.state.doc.nodeAt(pos);
  const [label, items] =
    node?.type === schema.nodes.note ? [w("styleNote"), noteItems(pos!)]
    : node?.type === schema.nodes.picture ? [w("picture"), pictureItems(node, pos!)]
    : b.here!.table ? [w("table"), tableItems()]
    : [w("styleBody"), textItems()];
  b.menu = { label, items, x, y, byKey };
  view.dispatch(view.state.tr.setMeta("held", true));
}

let answered = 0; // when a key opened a menu, as the system may tell of the same key press again

export function openMenu(view: EditorView, event: MouseEvent): boolean {
  const target = event.target as HTMLElement;
  // The notes under a paragraph are no text of the editor.
  if (target.closest(".under")) return false;
  event.preventDefault();
  if (event.timeStamp - answered < 600) return true;
  view.focus();
  const thing = target.closest("figure.b, sup.note");
  const pos = thing && nodeAt(view, thing);
  const { state } = view;
  if (pos !== null && state.doc.nodeAt(pos)?.type === schema.nodes.picture) view.dispatch(state.tr.setSelection(NodeSelection.create(state.doc, pos)));
  else if (pos === null) {
    // Beside the text of a cell, the place found may be in the next cell.
    const cell = target.closest("td");
    const from = cell && nodeAt(view, cell);
    const near = view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos;
    const out = from !== null && (near === undefined || near <= from || near >= from + state.doc.nodeAt(from)!.nodeSize);
    // Below the last line of a cell, the line above is meant and not the next cell.
    const at = out ? from + 1 : near;
    // What is chosen stays so when the click is inside it.
    const inside = target.closest(".selectedCell") || (at !== undefined && state.selection.ranges.some(({ $from, $to }) => $from.pos < $to.pos && $from.pos <= at && at <= $to.pos));
    if (at !== undefined && !inside) view.dispatch(state.tr.setSelection(TextSelection.near(state.doc.resolve(at), out ? 1 : -1)));
  }
  open(view, pos, event.clientX, event.clientY, false);
  return true;
}

export function menuKey(view: EditorView, event: KeyboardEvent): boolean {
  if (event.key !== "ContextMenu" && !(event.key === "F10" && event.shiftKey)) return false;
  event.preventDefault();
  answered = event.timeStamp;
  const { selection } = view.state;
  const { from, $head } = selection;
  // Just after the mark of a footnote counts as on it.
  const pos = selection instanceof NodeSelection ? from : $head.nodeBefore?.type === schema.nodes.note && selection.empty ? from - 1 : null;
  const box = selection instanceof NodeSelection ? (view.nodeDOM(from) as HTMLElement).getBoundingClientRect() : view.coordsAtPos($head.pos);
  open(view, pos, selection instanceof NodeSelection ? (box.left + box.right) / 2 : box.left, selection instanceof NodeSelection ? (box.top + box.bottom) / 2 : box.bottom + 4, true);
  return true;
}
