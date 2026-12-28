// Everything that changes a page, apart from its words.

import { invoke } from "@tauri-apps/api/core";
import * as dialog from "@tauri-apps/plugin-dialog";
import { app, guard, toast, w, type Reader } from "../app.svelte.ts";
import { agreeTo, ask } from "../consent.js";
import { ask as describe } from "../describe.svelte.ts";
import { PICTURES } from "../files.ts";
import { p } from "../pages/state.svelte.ts";
import { around, inTable, isPicture, type Box, type Line } from "./spots.ts";
import { at, blockOf, changes, goTo, info, inTurn, lineNow, linesOf, longer, ownPicture, partOf, r, reload, saveTyping, say, show, spots, sync, type BookInfo, type Copied } from "./state.svelte.ts";
import { ask as askTeam, closed, isChecked, isTaken, refreshTeam, reviewsOf, view, wantsSecond } from "../team/team.svelte.ts";
import { lookAgain } from "./checks.ts";

const panel = (id: string) => document.getElementById(id);

/** Does something to the shown page and shows what became of it. */
async function change(command: string, args: object, changed = [r.page!.id]) {
  await saveTyping();
  await invoke(command, { ...args });
  await reload(changed);
  changes.tell(changed);
}

// ---- back and on

const step = (command: "undo" | "redo") =>
  inTurn(async () => {
    app.toast = null;
    // What was only tried on the bench goes first.
    if (p.draft && command === "undo") return void (p.draft = null);
    await saveTyping();
    const where = await invoke<{ page: number; line: number | null; pages: number[] } | null>(command);
    if (!where) return;
    if (where.line === null && (app.screen === "pages" || !info(where.page))) await sync();
    else {
      await show(where.page, where.line, null, await invoke<BookInfo>("book"));
    }
    lookAgain(where.pages);
    if (where.line !== null && r.view !== "words" && app.screen === "review") await goTo(where.line);
  });
export const undo = step("undo");
export const redo = step("redo");

// ---- how lines look

/** The lines of the paragraph a line is in. In a table that is its cell. */
export function paragraphOf(id: number): number[] {
  const block = blockOf(id);
  if (block === null) return [];
  const lines = linesOf(block);
  const line = lines.find((l) => l.id === id)!;
  const cell = (l: Line) => l.cell && [l.cell.row, l.cell.col].join();
  return lines.filter((l) => cell(l) === cell(line)).map((l) => l.id);
}

/** The lines that the look is changed of. */
export const chosen = () => (r.chosen.length ? r.chosen : r.line === null ? [] : paragraphOf(r.line));

/** Chooses everything from the chosen line to this one. */
export function chooseTo(id: number) {
  const ids = r.page!.lines.map((l) => l.id);
  const both = [...chosen(), ...paragraphOf(id)].map((i) => ids.indexOf(i));
  r.chosen = ids.slice(Math.min(...both), Math.max(...both) + 1);
}

export const format = inTurn(async (how: object, ids: number[] = chosen()) => {
  if (ids.length) await change("format_lines", { ids, change: how });
});

/** Changes the kind of the chosen lines. A table changes as a whole. */
export const changeKind = inTurn(async (role: string) => {
  const { lines, id } = r.page!;
  const mine = chosen();
  const tables = lines.filter((l) => inTable(l) && mine.includes(l.id)).map((l) => l.cell!.table);
  const picked = lines.filter((l) => (mine.includes(l.id) && !isPicture(l)) || (inTable(l) && tables.includes(l.cell!.table)));
  if (role === "table") await change("new_table", { id, lines: picked.map((l) => lines.indexOf(l)) });
  else await change("format_lines", { ids: picked.map((l) => l.id), change: { role } });
});

export const changeTable = inTurn(async (how: string) => {
  const { lines, id } = r.page!;
  const { cell } = lineNow()!;
  await change("table", { id, line: lines.findIndex((l) => l.id === r.line), change: how });
  if (r.line !== null || !cell) return;
  // The cell is gone, so the work goes on in the one that took its place, or in the last before it.
  const near = r.page!.lines.filter((l) => l.cell?.table === cell.table && l.cell.row <= cell.row && l.cell.col <= cell.col);
  if (near.length) await goTo(near.at(-1)!.id);
});

/** Whether a change to its table can be made in the chosen cell. */
export function canChangeTable(how: string): boolean {
  const cell = lineNow()?.cell;
  if (!cell) return false;
  const shape = r.page!.tables[cell.table];
  if (how === "merge_next") return cell.col + cell.cols < shape.widths.length;
  if (how === "merge_below") return cell.row + cell.rows < shape.rows;
  return how !== "split" || cell.rows * cell.cols > 1;
}

// ---- blocks and lines

const isText = (block: number) => block >= 0 && block < r.page!.blocks.length && linesOf(block).every((l) => !l.cell && !isPicture(l));
export const canJoinBlock = (block: number) => isText(block) && isText(block + 1);
/** Whether the chosen line can begin a block of its own. */
export function canSplitBlock(block: number): boolean {
  const lines = linesOf(block);
  return isText(block) && lines.findIndex((l) => l.id === r.line) > 0 && lineNow()?.role !== "verse";
}
export const splitBlock = () => changeBlock({ split: r.page!.lines.findIndex((l) => l.id === r.line) });

/** Changes the block of the chosen line. */
export const changeBlock = inTurn(async (how: string | object, block = blockOf()) => {
  if (block === null) return;
  await change("change_block", { id: r.page!.id, block, change: how });
  if (how === "delete") toast(w("blockDeleted"), undo);
});

/** Changes the chosen line. */
export const changeLine = inTurn(async (how: string | object) => {
  const { lines, id } = r.page!;
  const place = lines.findIndex((l) => l.id === r.line);
  await change("change_line", { id, line: place, change: how });
  // The new line is the one to go on with.
  const next = r.page!.lines[how === "add" ? place + 1 : Math.min(place, r.page!.lines.length - 1)];
  if (next) await goTo(next.id);
});

/** Whether a line after the chosen one can be joined to it. */
export function canJoinLine(): boolean {
  const block = blockOf();
  if (block === null) return false;
  const lines = linesOf(block);
  const place = lines.findIndex((l) => l.id === r.line);
  return place < lines.length - 1 && !(lines[place].cell && lines[place + 1].cell?.col !== lines[place].cell!.col);
}

// ---- reading again

/** Reads the whole page again. */
export const readAgain = inTurn(async (reader: Reader) => {
  await saveTyping();
  const { id, lines } = r.page!;
  if (!(await agreeTo(reader, () => 1, lines.length > 0))) return;
  await invoke("read_again", { id, reader });
  await reload();
});

/** Reads a part of the page again, in the place of a block or where it belongs. */
export const readArea = longer(async (reader: Reader, box: Box, block: number | null) => {
  await saveTyping();
  if (!(await agreeTo(reader, () => 1))) return;
  const { id } = r.page!;
  say(w("readingPart"));
  try {
    const found = await invoke<boolean>("read_area", { id, corners: [box.x0, box.y0, box.x1, box.y1], block, reader });
    if (!found) return toast(w("noTextThere"));
  } finally {
    say(null);
  }
  r.area = null;
  if (r.page?.id !== id) return;
  await reload();
  lookAgain([id]);
  const inside = ({ bbox: b }: Line) => b.y0 >= box.y0 - 5 && b.y1 <= box.y1 + 5 && b.x0 < box.x1 && box.x0 < b.x1;
  const first = block === null ? r.page.lines.find(inside) : r.page.lines[r.page.blocks[block]?.start];
  if (first) await goTo(first.id);
});

/** The place of a block with a little room around it, so that no dot of its edges is lost. */
export function areaOf(block: number): Box {
  if (r.area?.block === block) return r.area.box;
  const lines = linesOf(block);
  const { x0, y0, x1, y1 } = around(lines);
  const room = 0.15 * Math.min(...lines.map((l) => l.bbox.y1 - l.bbox.y0));
  return { x0: Math.max(0, x0 - room), y0: Math.max(0, y0 - room), x1: Math.min(r.page!.width, x1 + room), y1: Math.min(r.page!.height, y1 + room) };
}

export const turnPage = longer(async () => {
  await saveTyping();
  await invoke("turn", { ids: [r.page!.id], quarters: 1 });
  await sync();
  toast(w("readAgainSoon", 1), undo);
});

/** Adds tashkeel to the chosen paragraphs or to the whole page. */
export const addTashkeel = longer(async (where: "paragraph" | "page") => {
  const lines = where === "page" ? [] : chosen();
  // An empty list would mean the whole page.
  if (where === "paragraph" && !lines.length) return toast(w("tashkeelChoose"));
  await saveTyping();
  const { id } = r.page!;
  if (!(await invoke<boolean>("add_tashkeel", { id, lines }))) return toast(w("tashkeelNone"));
  await reload([id]);
  changes.tell([id]);
});

// ---- pictures

/** Takes a box the person drew: around a picture, or around text to read. */
export async function takeBox(box: Box) {
  const kind = r.marking;
  r.marking = null;
  if (kind === "text") return readArea("offline", box, null);
  await newPicture(box);
}
const newPicture = inTurn(async (box: Box) => {
  const before = r.page!.lines.map((l) => l.id);
  await change("new_picture", { id: r.page!.id, corners: [box.x0, box.y0, box.x1, box.y1] });
  const made = r.page!.lines.find((l) => !before.includes(l.id));
  if (made) await goTo(made.id);
});

/** The picture that clearer copies were looked for, and what was copied before that. */
let sought: { line: number; before?: string } | null = null;

/** Shows a picture that the person copied from the results beside the one on the page. */
export const lookAtCopied = inTurn(async () => {
  const line = r.page?.lines.find((l) => l.id === sought?.line);
  if (!sought || !line || r.panel) return;
  const copied = await invoke<Copied | null>("look_at_copied");
  if (!copied || copied.mark === sought.before) return;
  sought.before = copied.mark;
  r.panel = { kind: "copied", line: line.id, copied };
});

/** Looks for clearer copies with Google. They are shown in a window of their own. */
export const searchPicture = longer(async (id: number) => {
  if (!(await ask(panel("search-picture")))) return;
  say(w("searching"));
  try {
    const before = await invoke<Copied | null>("look_at_copied");
    sought = { line: id, before: before?.mark };
    await invoke("search_picture", { id, title: w("searchWindow"), language: app.settings.language });
  } finally {
    say(null);
  }
});
/** Uses the copied picture that is shown, by its mark, or the one that was copied last. */
export const pastePicture = inTurn((id: number, shown?: string) => change("better_picture", { id, file: null, shown }));
export const pictureFromFile = inTurn(async (id: number) => {
  const file = await dialog.open({ filters: [{ name: w("picture"), extensions: PICTURES }] });
  if (file) await change("better_picture", { id, file });
});
export const describePicture = guard(async ({ id, bbox, better, description }: Line) => {
  const page = r.page!.id;
  const said = await describe({ picture: better ? ownPicture(better.id) : partOf(page, bbox), now: description });
  if (said && said !== "later" && r.page?.id === page) await setDescription(id, said.description);
});
const setDescription = inTurn((id: number, description: Line["description"]) => change("describe", { id, description }));
export const pictureAsPrinted = inTurn((id: number) => change("picture_as_printed", { id }));

// ---- what was found

export const fixVerse = inTurn((lines: number[]) => change("correct_verses", { id: r.page!.id, lines }));
export const verseAsRead = inTurn((lines: number[]) => change("verses_as_read", { id: r.page!.id, lines }));
export const useKnownVerses = inTurn((lines: number[]) => change("use_known_verses", { id: r.page!.id, lines }));
export const settle = inTurn((name: string) => change("settle_finding", { id: r.page!.id, name }, [r.page!.id]));

/** Notes that the page is right and goes to the next one that is not checked, or takes that back. */
export async function finishPage(done: boolean) {
  await saveTyping();
  const { id } = r.page!;
  // Whether no other person has to check this page after this one.
  const last = reviewsOf(id).length + 1 >= (view()?.about.reviews ?? 1);
  if (done && wantsSecond(id)) {
    // It was found right by somebody already, so only the name is added.
    await askTeam({ mark: { page: id, done } });
    await refreshTeam();
  } else {
    await invoke("set_done", { id, done });
    await reload();
  }
  if (!done) return;
  const { pages } = r.book!;
  const here = at();
  const next = [...pages.slice(here + 1), ...pages.slice(0, here)].find((p) => (!p.done || wantsSecond(p.id)) && !isTaken(p.id));
  if (next) await show(next.id);
  else toast(w(pages.every((p) => (p.id === id ? last : isChecked(p))) ? "allChecked" : "allYours"));
}
export const setDone = inTurn(finishPage);

/** Splits the chosen line before the word the cursor is in. */
export const canSplitLine = () => {
  const line = lineNow();
  return Boolean(line && r.word && r.word < spots(line).length);
};

export const readable = () => {
  const page = info();
  return Boolean(page && !page.wanted && !page.waiting && !r.busy && !closed());
};

/** Whether the chosen lines are bold, by the first of them. */
export const hasBold = () => Boolean(r.page?.lines.find((l) => l.id === chosen()[0])?.bold);
