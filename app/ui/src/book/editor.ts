// The editor of the flowing text.

import { baseKeymap } from "prosemirror-commands";
import { history, redo, redoDepth, undo, undoDepth } from "prosemirror-history";
import { keymap } from "prosemirror-keymap";
import { Fragment, Node, Slice } from "prosemirror-model";
import { EditorState, NodeSelection, Plugin, TextSelection, type Command } from "prosemirror-state";
import { goToNextCell, isInTable, tableEditing, TableMap } from "prosemirror-tables";
import { Decoration, DecorationSet, EditorView } from "prosemirror-view";
import { addBreak, addNote, addPageBreak, backspace, enter, mark, setStyle } from "./commands.ts";
import { menuKey, openMenu } from "./menus.ts";
import { describeAt, pastePlain } from "./pictures.ts";
import { countNotes, numbers } from "./numbers.ts";
import { schema } from "./schema.ts";
import { b, editor, findHeads, textChanged, type Here } from "./state.svelte.ts";

/** Pages of the scan do not begin a second time where a part of the text is copied to. */
function withoutPages(content: Fragment): Fragment {
  const out: Node[] = [];
  content.forEach((node) => {
    if (node.type === schema.nodes.page) return;
    const inside = node.copy(withoutPages(node.content));
    out.push(node.attrs.starts ? node.type.create({ ...node.attrs, starts: null }, inside.content, node.marks) : node.isText ? node : inside);
  });
  return Fragment.from(out);
}

const keys: Record<string, Command> = {
  Enter: enter,
  Backspace: backspace,
  "Shift-Enter": addBreak,
  "Mod-Enter": addPageBreak,
  "Mod-z": undo,
  "Shift-Mod-z": redo,
  "Mod-y": redo,
  "Mod-b": mark("bold"),
  "Mod-i": mark("italic"),
  "Mod-u": mark("underline"),
  "Mod-Alt-f": addNote,
  "Shift-Mod-v": () => (pastePlain(), true),
  "Mod-Alt-0": setStyle("body"),
  "Mod-Alt-1": setStyle("heading1"),
  "Mod-Alt-2": setStyle("heading2"),
  "Mod-Alt-3": setStyle("heading3"),
  Tab: goToNextCell(1),
  "Shift-Tab": goToNextCell(-1),
};

/** Where the thing is that an element of the page shows. */
export function nodeAt(view: EditorView, dom: Element): number {
  const at = view.posAtDOM(dom, 0);
  const is = (pos: number) => pos >= 0 && view.nodeDOM(pos) === dom;
  return is(at) ? at : is(at - 1) ? at - 1 : view.state.doc.resolve(at).before();
}

/** Columns that were added or removed leave no widths behind that fit. */
const widths = new Plugin({
  appendTransaction(changes, _, state) {
    if (!changes.some((tr) => tr.docChanged)) return null;
    const { tr } = state;
    state.doc.forEach((node, pos) => {
      if (node.type === schema.nodes.table && node.attrs.widths.length && TableMap.get(node).width !== node.attrs.widths.length) tr.setNodeAttribute(pos, "widths", []);
    });
    return tr.docChanged ? tr : null;
  },
});

/** Shows what is chosen while a menu has the keys, as the browser does so only for the text that has them. */
const held: Plugin<boolean> = new Plugin<boolean>({
  state: { init: () => false, apply: (tr, on) => tr.getMeta("held") ?? on },
  props: {
    decorations: (state) => {
      const { selection } = state;
      if (!held.getState(state) || !(selection instanceof TextSelection) || selection.empty) return null;
      return DecorationSet.create(state.doc, [Decoration.inline(selection.from, selection.to, { class: "held" })]);
    },
  },
});

/** What stands at the cursor. */
function look(state: EditorState): Here {
  const { selection, storedMarks } = state;
  const { $from } = selection;
  const node = selection instanceof NodeSelection ? selection.node : null;
  const block = $from.parent.type === schema.nodes.note ? $from.node(-1) : $from.parent;
  const inVerse = block.type === schema.nodes.half;
  const marks = storedMarks ?? (selection.empty ? $from.marks() : ($from.nodeAfter?.marks ?? $from.marks()));
  return {
    style: inVerse ? "verse" : (block.attrs.style ?? null),
    align: block.attrs.align ?? null,
    list: block.attrs.list ?? null,
    marks: Object.fromEntries(marks.map((m) => [m.type.name, m.attrs[m.type.name] ?? true])),
    table: isInTable(state),
    picture: node?.type === schema.nodes.picture ? { pos: selection.from, width: node.attrs.width } : null,
    note: node?.type === schema.nodes.note ? selection.from : null,
    undo: undoDepth(state) > 0,
    redo: redoDepth(state) > 0,
  };
}

/** Finds the headings again a moment after the last change, as a long book takes a while. */
let finding: ReturnType<typeof setTimeout>;

export function mount(place: HTMLElement, flow: { content?: unknown[] }, toPage: (id: number) => void): EditorView {
  const doc = Node.fromJSON(schema, flow.content?.length ? flow : { type: "doc", content: [{ type: "paragraph" }] });
  const click = new Plugin({
    props: {
      handleClick(view, _, event) {
        const target = event.target as HTMLElement;
        const figure = target.closest(".says")?.parentElement;
        if (figure) return describeAt(nodeAt(view, figure)), true;
        const line = target.closest<HTMLElement>(".under [data-at]");
        if (!line) return false;
        // The notes under a paragraph stand in the order of their marks in it.
        const box = line.closest(".under")!;
        const end = view.posAtDOM(box, 0);
        const all = countNotes(view.state.doc, false).filter(({ pos }) => view.state.doc.resolve(pos).after(1) === end);
        const note = all[Number(line.dataset.at)];
        if (note) view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, note.pos)));
        return Boolean(note);
      },
      handleDoubleClickOn(_view, _pos, node) {
        if (node.type !== schema.nodes.picture) return false;
        toPage(node.attrs.page);
        return true;
      },
      handleKeyDown: menuKey,
      handleDOMEvents: {
        contextmenu: openMenu,
        // The browser would put the cursor beside the nearest letter, which can be in another cell.
        mousedown: (_, event) => event.button === 2 && (event.preventDefault(), true),
      },
      transformPasted: (slice) => new Slice(withoutPages(slice.content), slice.openStart, slice.openEnd),
    },
  });
  const view = new EditorView(place, {
    state: EditorState.create({ doc, plugins: [click, keymap(keys), keymap(baseKeymap), history(), numbers(() => b.look?.paper.notes_by_page ?? true), widths, held, tableEditing()] }),
    attributes: { role: "textbox", "aria-multiline": "true", spellcheck: "false" },
    dispatchTransaction(tr) {
      const state = view.state.apply(tr);
      view.updateState(state);
      b.here = look(state);
      if (!tr.docChanged) return;
      textChanged(state.doc);
      clearTimeout(finding);
      finding = setTimeout(() => findHeads(state.doc), 400);
    },
  });
  editor.view = view;
  b.here = look(view.state);
  findHeads(doc);
  return view;
}

/** Does something to the text and gives it the keys again. */
export function run(command: Command) {
  const { view } = editor;
  if (!view) return;
  command(view.state, view.dispatch, view);
  // A new note is written in a place of its own, which takes the keys itself.
  if (b.here?.note === null) view.focus();
}
/** Whether something can be done where the cursor is. */
export const can = (command: Command) => Boolean(b.here && editor.view && command(editor.view.state));

export const undoText = () => run(undo);
export const redoText = () => run(redo);

/** The notes are counted in another way. */
export const countAgain = () => editor.view?.dispatch(editor.view.state.tr.setMeta("count", true));
