// The books of the library, and what can be done with them.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { app, guard, inWords, nameOf, problem, toast, w, watch, type Book, type Work } from "./app.svelte.ts";
import { stopCleaning } from "./files.ts";
import { forgetBook, renamed } from "./review/book.ts";

let asked = 0;

export async function refresh() {
  const mine = ++asked;
  const library = await invoke<typeof app.library>("library");
  // An answer to an earlier question may come after a later one.
  if (mine === asked) app.library = library;
}

export const titleOf = (book: Book) => book.book?.title ?? nameOf(book.path);
const byPath = (path: string) => app.library?.books.find((b) => b.path === path);

/** Keeps the library as it is on the disk, while books are read. */
export async function follow() {
  await listen("queue", watch(refresh));
  await listen<Work & { path: string | null }>("work", ({ payload }) => {
    const { path, step } = payload;
    if (!path) return tellCleaning(payload);
    // Now every page is taken from the files.
    if (step === "preparing") return refresh();
    if (step === "failed") {
      const book = byPath(path);
      app.problem = w("failedBook", book ? titleOf(book) : nameOf(path), inWords(payload.message ?? ""));
      return;
    }
    if (step === "finished") {
      // The review tells of its own book.
      if (payload.saved && !((app.screen === "review" || app.screen === "pages") && app.open?.path === path)) toast(w("savedTo", payload.saved));
    } else if (app.library?.queue.books[0] === path) app.library.queue.work = payload;
  });
  await refresh();
}

function tellCleaning({ step, done, total, saved, message }: Work) {
  if (step === "cleaning") app.task = { text: w("cleaning", done, total), done, total, stop: stopCleaning };
  else if (step === "failed") {
    app.task = null;
    problem(message);
  } else app.task = { text: w("savedTo", saved) };
}

export async function rename(book: Book, title: string) {
  await invoke("rename_book", { path: book.path, title });
  renamed(book.path, title);
  await refresh();
}

export const remove = guard(async (book: Book) => {
  const title = titleOf(book);
  const { path } = book;
  if (app.open?.path === path) forgetBook();
  const now = await invoke<string | null>("delete_book", { path });
  await refresh();
  if (!now) return toast(w("takenOff", title));
  toast(w("deleted", title), guard(async () => {
    app.toast = null;
    await invoke("restore_book", { path: now });
    await refresh();
  }));
});

export const setPaused = guard((paused: boolean) => invoke("pause", { paused }));

export const show = guard((path: string | null) => invoke("show_in_folder", { path }));

export type State = { text: string; kind: "busy" | "todo" | "done" | "bad"; done: number; total: number };

/** How far a book is, in words and in numbers. */
export function stateOf({ path, book, unopened, online, trouble, shared }: Book): State {
  if (!book) return { text: w("stateBroken"), kind: "bad", done: 0, total: 1 };
  const { queue } = app.library!;
  const total = book.pages + unopened;
  const left = book.waiting + unopened;
  const whole = { done: total - left, total };
  const place = queue.books.indexOf(path);
  if (place === 0 && !queue.paused) {
    const { step, done = 0, total: all = total } = queue.work ?? {};
    if (step === "opening") return { text: w("stateOpening"), kind: "busy", done, total: all };
    if (step === "on_battery") return { text: w("onBattery"), kind: "busy", ...whole };
    if (step === "reading") return { text: w("stateReading", done, all), kind: "busy", done, total: all };
    return { text: w("stateWaiting"), kind: "busy", ...whole };
  }
  if (place >= 0 && left) return { text: w("stateWaiting"), kind: "busy", ...whole };
  if (trouble) return { text: inWords(trouble), kind: "bad", ...whole };
  if (left) return { text: online.some((r) => r !== "screen_ai") ? w("stateOnline") : w("stateStopped", left), kind: "todo", ...whole };
  if (shared && !total) return { text: w("teamWaiting"), kind: "todo", done: 0, total: 0 };
  if (book.failed) return { text: w("stateFailed", book.failed), kind: "bad", ...whole };
  if (book.doubts) return { text: w("stateDoubts", book.doubts), kind: "todo", ...whole };
  return { text: w("stateDone"), kind: "done", ...whole };
}
