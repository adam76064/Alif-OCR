// What the review shows, and how it is loaded, typed in and moved through.

import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { tick } from "svelte";
import { MediaQuery } from "svelte/reactivity";
import { app, guard, type Reader } from "../app.svelte.ts";
import type { Menu } from "../menu.ts";
import type { Shape } from "../pages/shape.ts";
import { spotsOf, type Box, type Line, type Spot } from "./spots.ts";

export type PageInfo = {
  id: number;
  position: number;
  width: number;
  height: number;
  engine: string | null;
  wanted: Reader | null;
  error: string | null;
  doubts: number;
  done: boolean;
  settled: string[];
  shape: Shape;
  /** The picture is still to be made again. */
  stale: boolean;
  /** The page seems to lie on its side. */
  sideways: boolean;
  /** In a shared book: it waits for any computer of the team to read it. */
  waiting: boolean;
  /** In a shared book: its picture is missing until the person gives the file. */
  blank: boolean;
};
export type BookInfo = {
  title: string;
  path: string;
  pages: PageInfo[];
  undo: [boolean, boolean];
  unopened: number;
  online: Reader[];
  trouble: string | null;
  reading: boolean;
};
export type Page = {
  id: number;
  width: number;
  height: number;
  lines: Line[];
  tables: { rtl: boolean; rows: number; widths: number[] }[];
  /** The lines of each block, by their places. */
  blocks: { start: number; end: number }[];
};
export type Verse = { surah: number; first: number; last: number; lines: number[]; wrong: boolean; line: number; corrected: boolean };
export type Checks = { verses: Verse[]; poems: number[]; tables: number[]; notes: number[]; hard: boolean; turned: boolean };
export type Hadith = { lines: number[]; sources: { book: string; number: number }[]; words: [string, boolean][] };
/** A picture that was copied elsewhere. `mark` tells it from others. */
export type Copied = { mark: string; width: number; height: number };
export type KnownVerse = { lines: number[]; poet: string; title: string; halves: [string, boolean][][]; same: boolean };
export type View = "side" | "blocks" | "lines" | "words";
export type Panel = { kind: "everywhere" | "replace" } | { kind: "compare"; reader: Reader } | { kind: "hadith"; hadith: Hadith } | { kind: "poem"; verses: [number, KnownVerse][] } | { kind: "copied"; line: number; copied: Copied };

class Review {
  book = $state.raw<BookInfo | null>(null);
  page = $state.raw<Page | null>(null);
  /** The address of the picture of the page, once it is there. */
  picture = $state<string | null>(null);
  /** The line and the word in it that everything is about. */
  line = $state<number | null>(null);
  word = $state<number | null>(null);
  /** The lines that the look is changed of, when they are more than one paragraph. */
  chosen = $state.raw<number[]>([]);
  view = $state<View>("side");
  /** Whether the list of what to check is open where it has no place of its own. */
  open = $state(false);
  blocks = $state(false);
  /** Pixels on the screen for one of the page; without it the page is as wide as its side. */
  zoom = $state<number | null>(null);
  /** The person draws a box on the picture: around a picture, or around text to read. */
  marking = $state<"picture" | "text" | null>(null);
  /** The place a block of text was given by hand, before it is read again. */
  area = $state.raw<{ block: number; box: Box } | null>(null);
  checks = $state.raw<Record<number, Checks>>({});
  /** The verses that are in a collection of poetry, with their first lines. */
  poems = $state.raw<Record<number, [number, KnownVerse][]>>({});
  hadiths = $state.raw<Record<number, [number, Hadith][]>>({});
  panel = $state.raw<Panel | null>(null);
  /** Something is being done that the person waits for. */
  busy = $state(false);
  /** The menu that a right click opened. */
  menu = $state.raw<Menu | null>(null);
  /** The pictures the person found right block by block, by their lines. A page notes this only as a whole. */
  seen = $state.raw<number[]>([]);
  /** How many words were in doubt when the work word by word began. */
  start = $state(0);
}

export const r = new Review();
/** Whether the list of what to check has a place of its own. The style has the same size in it. */
export const wide = new MediaQuery("min-width: 1351px");

export function say(text: string | null, done?: number, total?: number) {
  app.note = text ? { text, done, total } : null;
}

let last: Promise<unknown> = Promise.resolve();
/** Something the person does that changes the book. The next one waits for it, however fast they are. */
export const inTurn = <T extends unknown[]>(work: (...values: T) => unknown) =>
  guard((...values: T) => {
    const now = last.catch(() => {}).then(() => work(...values));
    last = now;
    return now;
  });

/** The same, for what takes long enough that the buttons wait too. */
export const longer = <T extends unknown[]>(work: (...values: T) => unknown) =>
  inTurn(async (...values: T) => {
    r.busy = true;
    try {
      await work(...values);
    } finally {
      r.busy = false;
    }
  });

// ---- what is shown

const known = new WeakMap<Line, Spot[]>();
/** The words of a line. Lines are never changed, only replaced, so these are found once. */
export function spots(line: Line): Spot[] {
  if (!known.has(line)) known.set(line, spotsOf(line));
  return known.get(line)!;
}

export const lineNow = () => r.page?.lines.find((l) => l.id === r.line) ?? null;
export function wordNow(): { line: Line; spot: Spot } | null {
  const line = lineNow();
  const spot = line && r.word !== null ? spots(line)[r.word] : null;
  return line && spot ? { line, spot } : null;
}
export const info = (id = r.page?.id) => r.book?.pages.find((p) => p.id === id);
/** The place of the shown page in the book. */
export const at = () => r.book?.pages.findIndex((p) => p.id === r.page?.id) ?? -1;
/** The block a line stands in, by its number. */
export function blockOf(line = r.line): number | null {
  const place = r.page?.lines.findIndex((l) => l.id === line) ?? -1;
  const block = r.page?.blocks.findIndex((b) => b.start <= place && place < b.end) ?? -1;
  return block < 0 ? null : block;
}
export const linesOf = (block: number): Line[] => {
  const { start, end } = r.page!.blocks[block];
  return r.page!.lines.slice(start, end);
};

// ---- pictures

// Every book numbers its pages from 1, so the book is part of the address. So is the shape of the page, as its picture
// is another one with another shape.
const address = (name: string, id: number) =>
  `${convertFileSrc(name, "page")}?${encodeURIComponent(r.book?.path ?? "")}&${Object.values(info(id)?.shape ?? {}).join()}`;
export const scanOf = (id: number) => `${convertFileSrc(`scan-${id}`, "page")}?${encodeURIComponent(r.book?.path ?? "")}`;
export const pictureOf = (id: number) => address(String(id), id);
export const thumb = (id: number) => address(`thumb-${id}`, id);
export const ownPicture = (id: number) => address(`picture-${id}`, 0);
export const copiedPicture = (mark: string) => address(`copied-${mark}`, 0);
export const partOf = (id: number, b: Box) => address(`part-${[id, b.x0, b.y0, b.x1, b.y1].map(Math.round).join("-")}`, id);

/** The pages seen last and the next one, so that turning a page takes no time. */
const pictures = new Map<string, Promise<string>>();

function load(id: number): Promise<string> {
  const from = pictureOf(id);
  const kept = pictures.get(from) ?? fetch(from).then(async (answer) => URL.createObjectURL(await answer.blob()));
  pictures.delete(from);
  pictures.set(from, kept);
  for (const [old, picture] of pictures) {
    if (pictures.size <= 5) break;
    pictures.delete(old);
    picture.then(URL.revokeObjectURL, () => {});
  }
  return kept;
}

let pictured = "";

/** Shows the picture of the page as it is now. The one before stays until this one is there. */
export async function showPicture() {
  const page = info();
  if (!page || page.stale || page.blank) return;
  const { id } = page;
  const from = pictureOf(id);
  if (from === pictured && r.picture) return;
  pictured = from;
  const picture = await load(id);
  if (pictured !== from || r.page?.id !== id) return;
  r.picture = picture;
  const next = r.book?.pages[at() + 1];
  if (next && !next.blank) load(next.id).catch(() => {});
}

// ---- pages

let asked = 0;

/** Shows a page, and a line and a word on it. A new state of the book is taken over together with it. */
export async function show(id: number, line: number | null = null, word: number | null = null, news = r.book) {
  await saveTyping();
  const mine = ++asked;
  const page = await invoke<Page>("page", { id });
  // Its picture was just made, which tells how the page was straightened and cut.
  const stale = news?.pages.find((p) => p.id === id)?.stale;
  const book = stale ? await invoke<BookInfo>("book") : news;
  if (mine !== asked) return;
  if ((stale || news !== r.book) && book?.path === r.book?.path) r.book = book;
  const moved = r.page?.id !== id;
  r.page = { ...page, id };
  r.line = line;
  r.word = word;
  r.chosen = [];
  r.area = null;
  if (moved) {
    r.marking = null;
    r.picture = null;
  }
}

/** Takes over the pages after some were changed as sheets of paper: moved, deleted, cut or turned. */
export async function sync() {
  const [here, before] = [at(), info()];
  const book = await invoke<BookInfo>("book");
  if (book.path !== r.book?.path) return;
  const now = book.pages.find((p) => p.id === before?.id) ?? book.pages[Math.min(Math.max(here, 0), book.pages.length - 1)];
  const look = (p?: PageInfo) => p && [p.id, p.engine, ...Object.values(p.shape)].join();
  if (now && (now.stale || look(now) !== look(before))) await show(now.id, null, null, book);
  else r.book = book;
}

/** Takes over what was changed in the book. The place on the page stays. */
export async function reload(changed: number[] = r.page ? [r.page.id] : []) {
  const id = r.page?.id;
  const mine = asked;
  const [book, page] = await Promise.all([
    invoke<BookInfo>("book"),
    id !== undefined && changed.includes(id) ? invoke<Page>("page", { id }) : null,
  ]);
  if (book.path !== r.book?.path) return;
  r.book = book;
  if (!page || mine !== asked) return;
  r.page = { ...page, id: id! };
  // What was typed since is not in the book yet.
  if (typing) putText(typing.id, typing.text);
  if (!lineNow()) r.line = r.word = null;
  r.chosen = r.chosen.filter((c) => page.lines.some((l) => l.id === c));
}

// ---- typing

const PAUSE = 700; // ms before a change is saved while typing
let typing: { id: number; text: string; timer: ReturnType<typeof setTimeout> } | null = null;
export const isTyping = () => typing !== null;
/** Told of every page whose text changed, set by checks.ts, and of a page that is typed in, set by the team. */
export const changes = { tell: (_pages: number[]) => {}, begin: (_page: number) => {} };

function putText(id: number, text: string) {
  r.page = { ...r.page!, lines: r.page!.lines.map((l) => (l.id === id ? { ...l, text } : l)) };
}

export function type(id: number, text: string) {
  if (typing?.id !== id) changes.begin(r.page!.id);
  putText(id, text);
  clearTimeout(typing?.timer);
  typing = { id, text, timer: setTimeout(guard(saveTyping), PAUSE) };
}

export async function saveTyping() {
  if (typing) await saveLine(typing.id, typing.text);
}

/** Saves a line, which counts as reviewed from then on. */
export async function saveLine(id: number, text: string) {
  clearTimeout(typing?.timer);
  typing = null;
  const page = r.page!.id;
  await invoke("edit_line", { id, text });
  await reload([page]);
  changes.tell([page]);
}

// ---- moving

export const fieldOf = (id: number | null) => document.querySelector<HTMLTextAreaElement>(`#middle textarea[data-line="${id}"]`);

/** Goes to a line, and selects a word in it so that typing replaces it. */
export async function goTo(id: number, word: number | null = null) {
  r.line = id;
  r.word = word;
  await tick();
  const field = fieldOf(id);
  if (!field) {
    // A picture cannot take typing, so it is only shown.
    document.querySelector(`#middle [data-line="${id}"]`)?.scrollIntoView({ block: "center" });
    return;
  }
  field.focus({ preventScroll: true });
  const spot = word !== null && wordNow()?.spot;
  if (spot) field.setSelectionRange(spot.start, spot.end);
  field.scrollIntoView({ block: "nearest" });
}

export const turnTo = inTurn(async (step: number) => {
  const next = r.book?.pages[at() + step];
  if (next) await show(next.id);
});

/** A place in the text of the book, with what stands around it in its line. */
export type Place = { page: number; line: number; nth: number; before: string; here: string; after: string };
