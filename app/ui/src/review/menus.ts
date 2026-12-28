// What a right click offers in the review, by what was clicked: a word, a line, a cell, a picture, or the page.

import ArrowDown from "@lucide/svelte/icons/arrow-down";
import ArrowUp from "@lucide/svelte/icons/arrow-up";
import AlignCenter from "@lucide/svelte/icons/text-align-center";
import AlignEnd from "@lucide/svelte/icons/text-align-end";
import AlignStart from "@lucide/svelte/icons/text-align-start";
import Bold from "@lucide/svelte/icons/bold";
import BookmarkPlus from "@lucide/svelte/icons/bookmark-plus";
import Check from "@lucide/svelte/icons/check";
import ClipboardPaste from "@lucide/svelte/icons/clipboard-paste";
import Combine from "@lucide/svelte/icons/combine";
import Copy from "@lucide/svelte/icons/copy";
import FileImage from "@lucide/svelte/icons/file-image";
import FileText from "@lucide/svelte/icons/file-text";
import History from "@lucide/svelte/icons/history";
import ImageOff from "@lucide/svelte/icons/image-off";
import LayoutList from "@lucide/svelte/icons/layout-list";
import Pilcrow from "@lucide/svelte/icons/pilcrow";
import Plus from "@lucide/svelte/icons/plus";
import Replace from "@lucide/svelte/icons/replace";
import RotateCw from "@lucide/svelte/icons/rotate-cw";
import ScanEye from "@lucide/svelte/icons/scan-eye";
import ScanText from "@lucide/svelte/icons/scan-text";
import Scissors from "@lucide/svelte/icons/scissors";
import Search from "@lucide/svelte/icons/search";
import Split from "@lucide/svelte/icons/split";
import SquareDashed from "@lucide/svelte/icons/square-dashed";
import TableIcon from "@lucide/svelte/icons/table";
import Trash2 from "@lucide/svelte/icons/trash-2";
import Undo2 from "@lucide/svelte/icons/undo-2";
import { invoke } from "@tauri-apps/api/core";
import { guard, readers, w } from "../app.svelte.ts";
import { toldAgain, type Item, type Menu } from "../menu.ts";
import { closed, t, view } from "../team/team.svelte.ts";
import {
  addTashkeel, areaOf, canChangeTable, canJoinBlock, canJoinLine, canSplitBlock, canSplitLine, changeBlock, changeKind, changeLine, changeTable, chosen, describePicture,
  format, hasBold, pastePicture, pictureAsPrinted, pictureFromFile, readAgain, readArea, readable, searchPicture, setDone, splitBlock, turnPage,
} from "./edit.ts";
import { kindOf, KINDS, nameOf, TABLE } from "./kinds.ts";
import { inTable, isPicture, wordAt, type Line } from "./spots.ts";
import { blockOf, fieldOf, goTo, info, lineNow, r, show, spots, wordNow } from "./state.svelte.ts";
import { choices, choose, keepWord, learn } from "./words.ts";

type Items = (Item | null)[];

/** Puts a line between groups that have something in them. */
const groups = (...all: Items[]): Items => all.filter((g) => g.length).flatMap((g, k) => (k ? [null, ...g] : g));

// ---- a word and the text

function wordItems(): Items {
  if (!wordNow()?.spot.doubt) return [];
  const off = Boolean(closed());
  return [
    ...choices().map((other, i): Item => ({ name: other, ofBook: true, keys: `Alt ${i + 1}`, off, run: () => choose(i + 1) })),
    { name: w("asRead"), icon: Check, keys: "Alt 0", off, run: () => keepWord() },
    { name: `${w("everywhereTitle")}…`, icon: Replace, off, run: () => (r.panel = { kind: "everywhere" }) },
    { name: w("learn"), icon: BookmarkPlus, off, run: () => learn() },
  ];
}

/** Pastes as one line, in the place of what is chosen. */
const paste = guard(async () => {
  const { text } = await invoke<{ text: string | null }>("copied_text");
  const field = fieldOf(r.line);
  if (!text || !field) return;
  field.focus({ preventScroll: true });
  document.execCommand("insertText", false, text.trim().replace(/\s*\n\s*/g, " "));
});

function clipboardItems(field: HTMLTextAreaElement): Items {
  const nothing = field.selectionStart === field.selectionEnd;
  return [
    { name: w("cut"), icon: Scissors, keys: "Ctrl X", off: nothing || Boolean(closed()), run: () => document.execCommand("cut") },
    { name: w("copy"), icon: Copy, keys: "Ctrl C", off: nothing, run: () => document.execCommand("copy") },
    { name: w("paste"), icon: ClipboardPaste, keys: "Ctrl V", off: Boolean(closed()), run: paste },
  ];
}

function lineItems(): Items {
  const off = Boolean(closed());
  return [
    { name: w("addLine"), icon: Plus, off, run: () => changeLine("add") },
    { name: w("joinLine"), icon: Combine, off: off || !canJoinLine(), run: () => changeLine("join") },
    { name: w("splitLine"), icon: Split, off: off || !canSplitLine(), run: () => changeLine({ split: r.word }) },
    null,
    { name: w("deleteLine"), icon: Trash2, bad: true, off, run: () => changeLine("delete") },
  ];
}

function lookItems(line: Line): Item[] {
  const off = Boolean(closed());
  const first = r.page!.lines.find((l) => l.id === chosen()[0]) ?? line;
  const aligns = [["start", "alignStart", AlignStart], ["center", "alignCenter", AlignCenter], ["end", "alignEnd", AlignEnd]] as const;
  return [
    { name: w("kind"), icon: Pilcrow, off, items: KINDS.map(([kind, name]) => ({ name: w(name), on: kindOf(line.role) === kind, one: true, run: () => changeKind(kind) })) },
    { name: w("alignment"), icon: AlignStart, off, items: aligns.map(([align, name, icon]) => ({ name: w(name), icon, on: first.align === align, run: () => format({ align: first.align === align ? null : align }) })) },
    { name: w("bold"), icon: Bold, keys: "Ctrl B", on: hasBold(), off, run: () => format({ bold: !hasBold() }) },
  ];
}

// ---- blocks

function blockItems(block: number, line: Line): Items {
  const off = Boolean(closed());
  const area = areaOf(block);
  return groups(
    r.view === "blocks" ? [] : [{ name: w("blockAlone"), icon: LayoutList, run: guard(async () => ((r.view = "blocks"), goTo(line.id, r.word))) }],
    isPicture(line) ? [] : [
      { name: w("againPage"), icon: ScanText, off: !readable(), items: readers().map(([reader, name]) => ({ name, run: () => readArea(reader, area, block) })) },
      { name: w("addTashkeel"), off: off || r.busy, run: () => addTashkeel("paragraph") },
    ],
    [
      { name: w("moveUp"), icon: ArrowUp, off: off || block === 0, run: () => changeBlock({ move: block - 1 }, block) },
      { name: w("moveDown"), icon: ArrowDown, off: off || block >= r.page!.blocks.length - 1, run: () => changeBlock({ move: block + 2 }, block) },
      ...(isPicture(line) ? [] : [
        { name: w("joinBlock"), icon: Combine, off: off || !canJoinBlock(block), run: () => changeBlock("join", block) },
        { name: w("splitBlock"), icon: Split, off: off || !canSplitBlock(block), run: splitBlock },
      ]),
    ],
    [{ name: w("deleteBlock"), icon: Trash2, bad: true, off, run: () => changeBlock("delete", block) }],
  );
}

function pictureItems(line: Line, block: number): Items {
  const kept = line.role === "figure";
  const off = Boolean(closed());
  return groups(
    [
      { name: w("describe"), icon: ScanEye, off: off || !kept, run: () => describePicture(line) },
      { name: w(kept ? "pictureOut" : "pictureBack"), icon: ImageOff, off, run: () => format({ role: kept ? "header" : "figure" }, [line.id]) },
    ],
    kept ? [
      { name: w("pictureSearch"), icon: Search, off: off || r.busy, run: () => searchPicture(line.id) },
      { name: w("picturePaste"), icon: ClipboardPaste, off, run: () => pastePicture(line.id) },
      { name: w("pictureFile"), icon: FileImage, off, run: () => pictureFromFile(line.id) },
      { name: w("pictureAsPrinted"), icon: Undo2, off: off || !line.better, run: () => pictureAsPrinted(line.id) },
    ] : [],
    blockItems(block, line),
  );
}

// ---- the page

export function pageItems(): Items {
  const off = !readable();
  const others = readers().filter(([reader]) => reader !== "offline");
  return groups(
    r.view === "side" ? [{
      name: w("markMore"), icon: SquareDashed, off,
      items: (["text", "picture"] as const).map((kind) => ({ name: w(kind === "text" ? "markText" : "markPicture"), run: () => (r.marking = kind) })),
    }] : [],
    [
      { name: w("againPage"), icon: ScanText, off, items: readers().map(([reader, name]) => ({ name, run: () => readAgain(reader) })) },
      ...others.map(([reader, name]): Item => ({ name: w("compareWith", name), icon: Combine, off, run: () => (r.panel = { kind: "compare", reader }) })),
      { name: w("turn"), icon: RotateCw, off, run: () => turnPage() },
      { name: w("tashkeelAll"), off, run: () => addTashkeel("page") },
    ],
    [
      { name: w("replace"), icon: Replace, keys: "Ctrl F", run: () => (r.panel = { kind: "replace" }) },
      ...(view() ? [{ name: w("pageHistory"), icon: History, run: () => (t.panel = "history") }] : []),
    ],
    [{ name: w(info()?.done ? "uncheck" : "pageRight"), icon: Check, keys: "Ctrl D", off: !info()?.engine || Boolean(closed()), run: () => setDone(!info()!.done) }],
  );
}

/** The menu of the chosen line and word, or of the page. */
function here(): Pick<Menu, "label" | "items"> {
  const line = lineNow();
  const block = blockOf();
  if (!line || block === null) return { label: w("scopeThis"), items: pageItems() };
  const page: Item = { name: w("scopeThis"), icon: FileText, items: pageItems() };
  if (isPicture(line)) return { label: w("picture"), items: groups(pictureItems(line, block), [page]) };
  const field = fieldOf(line.id);
  if (r.view === "words") {
    const back = guard(async () => ((r.view = "side"), goTo(line.id, r.word)));
    return { label: w("viewWords"), items: groups(wordItems(), [{ name: w("showIt"), icon: ScanText, run: back }]) };
  }
  const table: Item[] = inTable(line)
    ? [{ name: w("table"), icon: TableIcon, off: Boolean(closed()), items: TABLE.map(([how, name]) => ({ name: w(name), off: !canChangeTable(how), run: () => changeTable(how) })) }]
    : [];
  return {
    label: nameOf(line.role),
    items: groups(wordItems(), field ? clipboardItems(field) : [], lookItems(line), [
      ...table,
      { name: w("thisLine"), items: lineItems() },
      { name: w("thisBlock"), items: blockItems(block, line) },
      page,
    ]),
  };
}

// ---- opening and closing

export function closeMenu(menu: Menu, back: boolean) {
  if (r.menu === menu) r.menu = null;
  if (back) fieldOf(r.line)?.focus({ preventScroll: true });
}

/** Two frames, so that the scrolling to what was chosen is over. A menu goes away when something scrolls. */
const settled = () => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));

/** The words behind the text of a field, which stand where the words of the field stand. */
const wordsBehind = (field: HTMLElement) => [...field.parentElement!.querySelectorAll<HTMLElement>(".back > span")];

/** Chooses what was clicked in a field. What is chosen in it stays so when the click is inside it. */
function chooseIn(field: HTMLTextAreaElement, x: number, y: number) {
  const line = r.page!.lines.find((l) => l.id === Number(field.dataset.line));
  if (!line) return;
  const nth = wordsBehind(field).findIndex((word) => [...word.getClientRects()].some((b) => b.left <= x && x <= b.right && b.top <= y && y <= b.bottom));
  const spot = spots(line)[nth];
  const { selectionStart: from, selectionEnd: to } = field;
  const inside = document.activeElement === field && from < to && spot && spot.start < to && from < spot.end;
  if (!r.chosen.includes(line.id)) r.chosen = [];
  r.line = line.id;
  field.focus({ preventScroll: true });
  if (!inside) field.setSelectionRange(spot?.start ?? field.value.length, spot?.end ?? field.value.length);
  r.word = inside ? wordAt(spots(line), from, to) : spot ? nth : null;
}

const openAt = guard(async (target: HTMLElement, x: number, y: number) => {
  const spot = target.closest<HTMLElement>("[data-spot]")?.dataset.spot?.split(",").map(Number);
  const thumb = target.closest<HTMLElement>("[data-page]")?.dataset.page;
  const block = target.closest(".block");
  const field = target.closest<HTMLTextAreaElement>("textarea[data-line]");
  const inBlock = block?.querySelector<HTMLElement>("[data-line]")?.dataset.line;
  const figure = target.closest<HTMLElement>(".figure[data-line]")?.dataset.line;
  let about = here;
  if (field) chooseIn(field, x, y);
  else if (thumb !== undefined) {
    if (Number(thumb) !== r.page?.id) await show(Number(thumb));
    about = () => ({ label: w("scopeThis"), items: pageItems() });
  } else if (spot && r.view === "words") {
    // It is the word that is shown already.
  } else if (spot) await goTo(spot[0], spot[1] ?? null);
  else if (figure) await goTo(Number(figure));
  else if (target.closest(".scan")) r.word = null;
  else if (inBlock) {
    if (blockOf(Number(inBlock)) !== blockOf()) await goTo(Number(inBlock));
  } else about = () => ({ label: w("scopeThis"), items: pageItems() });
  if (!field) await settled();
  r.menu = { ...about(), x, y, byKey: false };
});

export function openMenu(e: MouseEvent) {
  const target = e.target as HTMLElement;
  // Fields for a word or a search keep the menu of the system.
  if (target.closest("input, select, #check, .tools, #foot")) return;
  e.preventDefault();
  if (!r.marking && !toldAgain(e)) openAt(target, e.clientX, e.clientY);
}

export function menuByKey(e: KeyboardEvent) {
  const target = e.target as HTMLElement;
  if (target.closest("input, select, #check, .tools, #foot")) return;
  e.preventDefault();
  const line = lineNow();
  const field = target.closest<HTMLTextAreaElement>("textarea[data-line]");
  if (field && line) r.word = wordAt(spots(line), field.selectionStart, field.selectionEnd);
  const thumb = target.closest("[data-page]");
  const from = (field && r.word !== null && wordsBehind(field)[r.word])
    || field || thumb || (line && document.querySelector(`#middle .figure[data-line="${line.id}"]`)) || document.querySelector("#middle")!;
  const box = from.getBoundingClientRect();
  const about = thumb || (!field && !line) ? { label: w("scopeThis"), items: pageItems() } : here();
  // Under a word, and in the middle of what is larger.
  const small = box.height < 80;
  r.menu = { ...about, x: field || thumb ? box.left : (box.left + box.right) / 2, y: small ? box.bottom + 4 : (box.top + box.bottom) / 2, byKey: true };
}
