// The open book as flowing text: loading and saving it, its look, and what the editor tells the buttons.

import { invoke } from "@tauri-apps/api/core";
import type { Node } from "prosemirror-model";
import type { EditorView } from "prosemirror-view";
import type { Component } from "svelte";
import { app, guard } from "../app.svelte.ts";
import { reload, type PageInfo } from "../review/state.svelte.ts";
import type { Look } from "./look.ts";
import { TITLES } from "./schema.ts";

export type Details = { author: string; editor: string; publisher: string; year: string; volume: string };
export type Options = { same_pages: boolean; title_page: boolean; contents: boolean; cover: boolean; tashkeel: boolean; digits: "printed" | "arabic" | "latin"; range: [number, number] | null };
export type BookText = { flow: any; own: boolean; look: Look; title: string; details: Details; options: Options; pages: PageInfo[] };
export type Fonts = { names: string[]; closest: string | null; chosen: string | null };
/** What stands where the cursor is, for the buttons. */
export type Here = {
  style: string | null;
  align: string | null;
  list: string | null;
  marks: Record<string, any>;
  table: boolean;
  picture: { pos: number; width: number } | null;
  note: number | null;
  undo: boolean;
  redo: boolean;
};

/** One thing in a menu. `on` tells of those that can be on, and `one` that only one of them can. */
export type Item = {
  name: string;
  icon?: Component;
  keys?: string;
  off?: boolean;
  on?: boolean;
  one?: boolean;
  bad?: boolean;
  items?: (Item | null)[];
  run?: () => void;
};
/** A menu at a place in the window. Without an item there is a line. */
export type Menu = { label: string; items: (Item | null)[]; x: number; y: number; byKey: boolean };

// The font of a file when none is like the book.
export const USUAL_FONT = "Times New Roman";
const PAUSE = 1200; // ms without typing before the text is saved

class BookState {
  text = $state.raw<BookText | null>(null);
  look = $state<Look | null>(null);
  fonts = $state.raw<Fonts | null>(null);
  heads = $state.raw<{ pos: number; level: number; text: string; page: number | null }[]>([]);
  here = $state.raw<Here | null>(null);
  own = $state(false);
  /** The styles panel, where it has no place of its own. */
  open = $state(false);
  /** The menu that a right click opened. */
  menu = $state.raw<Menu | null>(null);
  /** The pictures without a description are asked about when the screen is shown. */
  describing = false;
}

export const b = new BookState();
/** The editor, while the book screen is shown. */
export const editor = { view: null as EditorView | null };

export const loadText = async () => {
  await saveText();
  const text = await invoke<BookText>("book_text");
  b.text = text;
  b.look = text.look;
  b.own = text.own;
};

/** Looks for the fonts of this computer, and for the one most like the book. It can take a few seconds. */
export const loadFonts = guard(async () => {
  const path = app.open?.path;
  const fonts = await invoke<Fonts>("fonts");
  if (app.open?.path === path) b.fonts = fonts;
});

export function forgetText() {
  Object.assign(b, { text: null, look: null, fonts: null, heads: [], here: null, own: false, open: false, menu: null });
}

/** The font of the text that has none of its own. */
export const bookFont = () => b.fonts?.chosen || b.fonts?.closest || USUAL_FONT;

export async function chooseFont(name: string | null) {
  await invoke("set_font", { name });
  b.fonts = { ...b.fonts!, chosen: name };
}

// ---- saving

let waiting: { timer: ReturnType<typeof setTimeout>; doc: Node } | null = null;
let look: ReturnType<typeof setTimeout> | null = null;

export function textChanged(doc: Node) {
  clearTimeout(waiting?.timer);
  waiting = { doc, timer: setTimeout(guard(saveText), PAUSE) };
}

export function lookChanged() {
  clearTimeout(look ?? undefined);
  look = setTimeout(guard(saveText), PAUSE / 2);
}

export async function saveText() {
  if (waiting) {
    clearTimeout(waiting.timer);
    const { doc } = waiting;
    waiting = null;
    // What pictures show is kept with their pages, which the review screen has to know.
    const pages = await invoke<boolean>("save_text", { flow: doc.toJSON() });
    b.own = true;
    if (pages) await reload();
  }
  if (look) {
    clearTimeout(look);
    look = null;
    await invoke("set_look", { look: $state.snapshot(b.look) });
  }
}

/** Throws away what was changed here, so that the text of the pages counts again. */
export async function startAgain() {
  clearTimeout(waiting?.timer);
  waiting = null;
  await invoke("save_text", { flow: null });
  await loadText();
}

/** Finds the headings, with the page of the scan each one is on. */
export function findHeads(doc: Node) {
  const heads: typeof b.heads = [];
  let page: number | null = null;
  doc.descendants((node, pos) => {
    page = node.attrs.starts?.number ?? (node.type.name === "page" ? node.attrs.number : page);
    const level = TITLES.indexOf(node.attrs.style) + 1;
    const text = level && node.textContent.trim();
    if (text) heads.push({ pos, level, text, page });
    return node.inlineContent && node.type.name !== "note";
  });
  b.heads = heads;
}
