// The open book: opening and closing it, and following its reading.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { app, guard, problem, w, watch, type Reader, type Work } from "../app.svelte.ts";
import { saveText } from "../book/state.svelte.ts";
import { agreeTo } from "../consent.js";
import { p } from "../pages/state.svelte.ts";
import { lookAgain, lookOver } from "./checks.ts";
import { followTeam, forgetTeam, isTaken, refreshTeam, wantsSecond } from "../team/team.svelte.ts";
import { info, r, reload, saveTyping, say, show, type BookInfo } from "./state.svelte.ts";

const PATIENCE = 20000; // ms without news from an online service before the person is told

let lastWork: Work | null = null;
let changing = false; // one book is making way for another
let slow: ReturnType<typeof setTimeout>; // tells of a service that takes long to answer

/** Pages still to be read, also those not taken from their files yet. */
export const unread = () => (r.book ? r.book.pages.filter((p) => p.wanted).length + r.book.unopened : 0);

/** Shows the open book again, or opens another one. */
export const openBook = guard(async (path: string) => {
  if (r.book?.path !== path) {
    await saveTyping();
    await saveText();
    await openAndShow(path);
  }
  if (r.book) app.screen = "review";
});

export async function closeBook() {
  if (!r.book) return;
  await saveTyping();
  await saveText();
  await invoke("close_book");
  forgetBook();
}

/** Empties the review, once its book is closed or gone. */
export function forgetBook() {
  clearTimeout(slow);
  lastWork = null;
  empty();
  r.book = app.open = null;
  say(null);
  if (app.screen !== "settings") app.screen = "library";
}

function empty() {
  forgetTeam();
  Object.assign(r, { page: null, picture: null, line: null, word: null, chosen: [], area: null, marking: null, panel: null, menu: null, seen: [], checks: {}, hadiths: {}, poems: {} });
  p.draft = null;
  p.picked = [];
  p.from = null;
}

/** Follows a new name of the book. */
export function renamed(path: string, title: string) {
  if (r.book?.path !== path) return;
  r.book = { ...r.book, title };
  app.open!.title = title;
}

async function openAndShow(path: string) {
  changing = true;
  try {
    await invoke("open_book", { path });
    lastWork = null;
    say(null);
    await showBook();
  } finally {
    changing = false;
  }
  if (lastWork) {
    // What was told in between was passed over, and counted the pages of the book before.
    await reload([]);
    if (!r.page && r.book!.pages.length) await show(r.book!.pages[0].id);
    if (lastWork) showWork(lastWork);
  }
  // The work can fail before the book is shown.
  await showTrouble();
}

async function showBook() {
  const book = await invoke<BookInfo>("book");
  empty();
  r.book = book;
  r.view = app.settings.view as typeof r.view;
  app.open = { title: book.title, path: book.path };
  await refreshTeam();
  // The first page that is not checked is where the work goes on.
  const first = book.pages.find((p) => (!p.done || wantsSecond(p.id)) && !isTaken(p.id)) ?? book.pages[0];
  if (first) await show(first.id);
  lookOver();
}

// ---- reading

export const resume = guard(async (offline: boolean) => {
  // Pages that have a text already are to be read again.
  const replaces = (reader: Reader) => r.book!.pages.some((p) => p.engine && p.wanted === reader);
  if (!offline) for (const reader of r.book!.online) if (!(await agreeTo(reader, unread, replaces(reader)))) return;
  await invoke("resume", { offline });
  await reload([]);
});

/** Tells again how the reading goes, in another language. */
export function tellAgain() {
  if (lastWork) showWork(lastWork);
}

function showWork(work: Work) {
  lastWork = work;
  const { step, done, total } = work;
  if (step === "opening") say(w("opening", done, total), done, total);
  if (step === "preparing") say(w("preparing"));
  if (step === "on_battery") say(w("onBattery"));
  clearTimeout(slow);
  if (step === "reading") {
    say(w("reading", done, total), done, total);
    const online = r.book?.pages.some((p) => p.wanted && p.wanted !== "offline");
    if (online) slow = setTimeout(() => say(`${w("reading", done, total)}. ${w("slow")}`, done, total), PATIENCE);
  }
  if (step === "finished") sayFinished(work.saved);
}

function sayFinished(saved?: string | null) {
  const failed = r.book?.pages.filter((p) => p.error).length ?? 0;
  if (saved) say(failed ? w("savedPart", saved, failed) : w("savedTo", saved));
  else say(failed ? w("finishedPart", failed) : w("finished"));
}

const state = () => JSON.stringify(r.book?.pages.map((p) => [p.id, p.engine, p.wanted, p.error]) ?? []);

const showProgress = watch(async ({ payload }: { payload: Work & { path: string | null } }) => {
  if (!r.book || payload.path !== r.book.path) return;
  if (payload.step === "failed") {
    lastWork = null;
    clearTimeout(slow);
    say(null);
    if (!changing) await showTrouble();
    return;
  }
  showWork(payload);
  if (changing) return;
  const before: unknown[][] = JSON.parse(state());
  const here = r.page && info();
  await reload([]);
  if (!r.book) return;
  if (payload.step === "finished") sayFinished(payload.saved);
  if (!r.page && r.book.pages.length) await show(r.book.pages[0].id);
  // Reading the whole book can show that a page header is really a title.
  else if (here && (payload.step === "finished" || JSON.stringify(here) !== JSON.stringify(info()))) await reload();
  const old = new Map(before.map((p) => [p[0], JSON.stringify(p)]));
  const now: unknown[][] = JSON.parse(state());
  const read = now.filter((p) => p[1] && !p[2] && old.get(p[0]) !== JSON.stringify(p)).map((p) => p[0] as number);
  if (read.length) lookAgain(read);
});

/** The queue was paused or went on, or another book took its turn. */
const followQueue = watch(async () => {
  if (!r.book || changing) return;
  const { path } = r.book;
  const now = await invoke<BookInfo>("book").catch(() => null);
  if (now?.path !== path || r.book?.path !== path) return;
  r.book = now;
  if (!now.reading && lastWork && !["finished", "failed"].includes(lastWork.step)) {
    lastWork = null;
    clearTimeout(slow);
    say(null);
  }
});

/** Tells why the work on the book failed, if it did. */
async function showTrouble() {
  const now = await invoke<BookInfo>("book").catch(() => null);
  if (!now?.trouble) return;
  r.book = now;
  // Nothing could be opened, so there is no book to show.
  if (!now.pages.length) await closeBook();
  problem(now.trouble);
}

export async function follow() {
  listen("work", showProgress);
  listen("queue", followQueue);
  followTeam();
  listen("closing", async () => {
    await guard(saveTyping)();
    await guard(saveText)();
    await invoke("quit");
  });
  // The window can be reloaded while a book is open, and a book can be given to the program at its start.
  if (await invoke("book").catch(() => null)) {
    await showBook();
    app.screen = "review";
    await showTrouble();
  }
}
