// Choosing files, and what starts from them.

import { invoke } from "@tauri-apps/api/core";
import * as dialog from "@tauri-apps/plugin-dialog";
import { app, guard, toast, w, watch } from "./app.svelte.ts";
import { ask } from "./consent.js";
import { openBook } from "./review/book.ts";
import { t, takeFiles } from "./team/team.svelte.ts";

export const PICTURES = ["png", "jpg", "jpeg", "tif", "tiff", "bmp", "webp"];
const PAGES = ["pdf", ...PICTURES];
const KINDS = [["word", "docx"], ["searchable", "pdf"], ["ebook", "epub"], ["plain", "txt"], ["data", "json"]];

const endingOf = (file: string) => file.match(/\.([^.\\/]+)$/)?.[1].toLowerCase() ?? "";
const pickFiles = () => dialog.open({ multiple: true, filters: [{ name: w("documents"), extensions: PAGES }] });

/** Takes files that were chosen or dropped: a saved book is opened, others become a new one. */
export async function take(files: string[]) {
  const book = files.find((f) => endingOf(f) === "alif");
  if (book) return openBook(book);
  const known = files.filter((f) => PAGES.includes(endingOf(f)));
  if (known.length) {
    // The book waits for the files its pages come from.
    if (t.team?.needed.length && ["review", "pages"].includes(app.screen)) return takeFiles(known);
    // On the pages of a book they go into it.
    app.adding = app.screen === "pages";
    app.files = known;
  }
  else toast(w("notThese"));
}

/** Files that were opened with the app while it was running already. */
export const takeAsked = watch(async () => {
  const files = await invoke<string[]>("take_asked");
  if (files.length) await take(files);
});

export const newBook = guard(async () => {
  const files = await pickFiles();
  if (files) await take(files);
});

/** Two pages that come with the app, to see how it works. */
export const trySamples = guard(async () => {
  app.adding = false;
  app.files = [await invoke<string>("sample_pages")];
});

export const openOther = guard(async () => {
  const path = await dialog.open({ filters: [{ name: w("book"), extensions: ["alif"] }] });
  if (path) await openBook(path);
});

export const kindsOfFile = () => KINDS.map(([name, ending]) => [ending, w(name)] as const);

/** Asks where to save, with the usual kind of file first. */
export async function pickTarget(name: string, usual = app.settings.file, only = false) {
  const kinds = KINDS.filter(([, ending]) => !only || ending === usual).sort((a, b) => Number(b[1] === usual) - Number(a[1] === usual));
  const path = await dialog.save({
    defaultPath: `${name}.${usual}`,
    filters: kinds.map(([name, ending]) => ({ name: w(name), extensions: [ending] })),
  });
  return path && !kinds.some(([, ending]) => ending === endingOf(path)) ? `${path}.${usual}` : path;
}

export const cleanOnly = guard(async () => {
  const panel = document.getElementById("cleaning") as HTMLDialogElement;
  if (!(await ask(panel))) return;
  const steps = Object.fromEntries([...panel.querySelectorAll<HTMLInputElement>("[type=checkbox]")].map((i) => [i.name, i.checked]));
  const files = await pickFiles();
  if (!files) return;
  const name = `${files[0].replace(/\.[^.\\/]*$/, "")} - ${w("cleanName")}`;
  const kind = panel.querySelector<HTMLInputElement>("[name=kind]:checked")!.value;
  // The folder is made by the app, so its name is asked for the same way as a file's.
  let to = await dialog.save(
    kind === "pdf" ? { defaultPath: `${name}.pdf`, filters: [{ name: w("pdf"), extensions: ["pdf"] }] } : { defaultPath: name },
  );
  if (!to) return;
  if (kind === "pdf" && !/\.pdf$/i.test(to)) to += ".pdf";
  if (kind === "folder") to = to.replace(/\.pdf$/i, "");
  await invoke("clean", { files, steps, to });
});

export const stopCleaning = guard(async () => {
  await invoke("stop_cleaning");
  app.task = { text: w("stopped") };
});
