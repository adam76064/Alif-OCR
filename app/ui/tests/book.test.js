import assert from "node:assert/strict";
import { test } from "node:test";
import { EditorState, NodeSelection, TextSelection } from "prosemirror-state";
import { addColumnAfter, addColumnBefore, addRowBefore } from "prosemirror-tables";
import { describe, removeAt, sameLine, setTable } from "../src/book/commands.ts";
import { schema } from "../src/book/schema.ts";

const words = (text) => ({ type: "paragraph", content: [{ type: "text", text }] });
const picture = (line) => ({ type: "picture", attrs: { page: 1, place: { x0: 0, y0: 0, x1: 5, y1: 5 }, line, width: 0.5, shape: 1 } });
const table = {
  type: "table",
  attrs: { rtl: true, widths: [0.5, 0.5] },
  content: [["أ", "ب"], ["ج", "د"]].map((row) => ({ type: "table_row", content: row.map((text) => ({ type: "table_cell", content: [words(text)] })) })),
};
const begin = (...content) => EditorState.create({ doc: schema.nodeFromJSON({ type: "doc", content }) });
/** The state after a command, which has to be possible. */
function after(state, command) {
  let next = null;
  assert.equal(command(state), true);
  command(state, (tr) => (next = state.apply(tr)));
  return next;
}
const cells = (state) => {
  const rows = [];
  state.doc.firstChild.forEach((row) => rows.push(Array.from({ length: row.childCount }, (_, i) => row.child(i).textContent)));
  return rows;
};

test("a table gets rows and columns, a header and a direction", () => {
  const start = begin(table);
  const state = start.apply(start.tr.setSelection(TextSelection.create(start.doc, 4)));
  assert.deepEqual(cells(after(state, addRowBefore)), [["", ""], ["أ", "ب"], ["ج", "د"]]);
  assert.deepEqual(cells(after(state, addColumnBefore)), [["", "أ", "ب"], ["", "ج", "د"]]);
  assert.deepEqual(cells(after(state, addColumnAfter)), [["أ", "", "ب"], ["ج", "", "د"]]);
  assert.equal(after(state, setTable("header", true)).doc.firstChild.attrs.header, true);
  assert.equal(after(state, setTable("rtl", false)).doc.firstChild.attrs.rtl, false);
  assert.equal(setTable("header", true)(begin(words("نص"))), false);
});

test("a description goes to every copy of a picture and to no other", () => {
  const state = begin(picture(7), words("نص"), picture(7), picture(8), picture(null));
  assert.equal(sameLine(state.doc, 7).length, 2);
  const said = { text: "امرأة", decoration: false };
  const shown = (s) => Array.from({ length: s.doc.childCount }, (_, i) => s.doc.child(i)).filter((n) => n.type.name === "picture").map((n) => n.attrs.description?.text ?? null);
  assert.deepEqual(shown(after(state, describe(0, said))), ["امرأة", "امرأة", null, null]);
  // Without a line it is alone.
  assert.deepEqual(shown(after(state, describe(state.doc.content.size - 1, said))), [null, null, null, "امرأة"]);
});

test("something always stays to write in", () => {
  const alone = begin(picture(7));
  const state = alone.apply(alone.tr.setSelection(NodeSelection.create(alone.doc, 0)));
  assert.equal(after(state, removeAt(0)).doc.firstChild.type.name, "paragraph");
  assert.equal(after(begin(words("نص"), picture(7)), removeAt(4)).doc.childCount, 1);
});
