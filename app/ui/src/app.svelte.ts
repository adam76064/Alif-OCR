// What every part of the window shares: the settings, the words, and what is shown now.

import { invoke } from "@tauri-apps/api/core";
import { WORDS } from "./words.js";

export type Reader = "offline" | "screen_ai" | "lens" | "ai";
export type Steps = { split: boolean; flatten: boolean; straighten: boolean; trim: boolean; whiten: boolean; specks: boolean; black_white: boolean };
export type Settings = {
  language: "ar" | "en" | null;
  start: string;
  colours: string;
  accent: string;
  white_paper: boolean;
  size: number;
  font: string;
  text_size: number;
  folder: string | null;
  reader: Reader;
  tongue: string;
  /** What the others of a team see this person as. */
  name: string;
  /** Read waiting pages for the teams this computer is in. */
  help_read: boolean;
  /** The address of a relay of their own, for online teams. */
  relay: string;
  offer: boolean;
  quiet: boolean;
  save_battery: boolean;
  updates: boolean;
  steps: Steps;
  verses: boolean;
  hadiths: boolean;
  /** Who suggests what a picture shows. */
  describer: "mirage" | "arabic" | "ai";
  view: string;
  strict: string;
  suggest: boolean;
  go_on: boolean;
  lens: boolean;
  ai: boolean;
  /** The most to pay for AI in a month, in dollars; 0 for no limit. */
  ai_limit: number;
  file: string;
  /** How the files of a book are made, unless the person chose otherwise for it. */
  export: { same_pages: boolean; title_page: boolean; contents: boolean; cover: boolean; tashkeel: boolean; digits: string; range: null };
};
export type Work = { step: string; done?: number; total?: number; saved?: string | null; message?: string };
export type Book = {
  path: string;
  changed: number;
  book: { title: string; pages: number; waiting: number; failed: number; doubts: number } | null;
  unopened: number;
  online: Reader[];
  trouble: string | null;
  elsewhere: boolean;
  /** Several people work on it. */
  shared: boolean;
};
export type Library = {
  folder: string;
  books: Book[];
  queue: { books: string[]; paused: boolean; work: Work | null };
  last: string | null;
};
/** Something told in a strip under the top bar, with a bar when it takes a while. */
export type Note = { text: string; done?: number; total?: number; stop?: () => void } | null;
export type Screen = "library" | "pages" | "review" | "book" | "export" | "settings";

export const app = $state({
  settings: {} as Settings,
  screen: "library" as Screen,
  /** The page of the settings that is shown. */
  group: "general",
  /** The book open in the review. */
  open: null as { title: string; path: string } | null,
  library: null as Library | null,
  /** What the review tells about its book. */
  note: null as Note,
  /** Work that is about no book in the library. */
  task: null as Note,
  problem: null as string | null,
  toast: null as { text: string; undo?: () => void; name?: string } | null,
  hasScreenAi: false,
  /** Files a new book is about to be made from. */
  files: null as string[] | null,
  /** They are for the open book, not for a new one. */
  adding: false,
  finder: false,
  help: false,
  tour: false,
});

/** The words for a key in the chosen language. */
export function w(key: string, ...values: unknown[]): any {
  const word = (WORDS as any)[app.settings.language ?? "en"][key];
  return typeof word === "function" ? word(...values) : word;
}

export async function loadSettings() {
  const saved = await invoke<Settings>("settings");
  if (!saved.language) {
    // Before there was a file of settings, the window kept these itself.
    saved.language = (localStorage.getItem("language") as "ar" | "en") ?? (navigator.language.startsWith("ar") ? "ar" : "en");
    saved.hadiths = Boolean(localStorage.getItem("hadiths"));
  }
  if (saved.hadiths) saved.hadiths = await invoke<boolean>("has_hadiths");
  app.hasScreenAi = await invoke<boolean>("screen_ai");
  app.settings = saved;
}

export async function change(part: Partial<Settings>) {
  Object.assign(app.settings, part);
  await invoke("set_settings", { settings: $state.snapshot(app.settings) });
}

/** The reader for new books: the usual one, unless it is not there any more or was turned off. */
export function usualReader(): Reader {
  const { reader, lens, ai } = app.settings;
  const there = { offline: true, screen_ai: app.hasScreenAi, lens, ai }[reader];
  return there ? reader : "offline";
}

/** The readers that can be chosen, with their names. */
export function readers(): [Reader, string][] {
  const { lens, ai } = app.settings;
  const all: [Reader, string, boolean][] = [["offline", "builtIn", true], ["screen_ai", "screenAi", app.hasScreenAi], ["lens", "lens", lens], ["ai", "aiReader", ai]];
  return all.filter(([, , there]) => there).map(([reader, name]) => [reader, w(name)]);
}

/** Whether a key was meant for a letter. Its place counts too, so shortcuts work with an Arabic keyboard. */
export const isKey = (e: KeyboardEvent, letter: string) => e.key.toLowerCase() === letter || e.code === `Key${letter.toUpperCase()}`;

export function problem(error: unknown) {
  app.problem = error ? inWords(String(error)) : null;
}

/** Errors come in English; the interface may not be. */
export function inWords(error: string): string {
  for (const [form, say] of w("errors")) {
    const found = error.match(form);
    if (found) return say(found[1], error);
  }
  return error.replace(/^./, (c) => c.toUpperCase());
}

/** Work that goes on by itself. The person is told of its errors, but keeps those told before. */
export const watch = <T extends unknown[]>(work: (...values: T) => unknown) => async (...values: T) => {
  try {
    await work(...values);
  } catch (e) {
    problem(e);
  }
};

/** Something the person does. An error told before is done with. */
export const guard = <T extends unknown[]>(work: (...values: T) => unknown) =>
  watch((...values: T) => {
    problem(null);
    return work(...values);
  });

let toastTimer: ReturnType<typeof setTimeout>;
/** Tells something for a moment, with a button that takes it back or does what `name` says. */
export function toast(text: string, undo?: () => void, name?: string) {
  app.toast = { text, undo, name };
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (app.toast = null), undo ? 9000 : 5000);
}

export const nameOf = (path: string) => path.replace(/^.*[\\/]/, "").replace(/\.[^.]*$/, "");
