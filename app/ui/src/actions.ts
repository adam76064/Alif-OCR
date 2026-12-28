// Everything that can be done from anywhere, for the search and for the keys.

import BookOpen from "@lucide/svelte/icons/book-open";
import BookType from "@lucide/svelte/icons/book-type";
import Files from "@lucide/svelte/icons/files";
import CircleQuestionMark from "@lucide/svelte/icons/circle-question-mark";
import FileDown from "@lucide/svelte/icons/file-down";
import FolderOpen from "@lucide/svelte/icons/folder-open";
import Languages from "@lucide/svelte/icons/languages";
import LibraryIcon from "@lucide/svelte/icons/library";
import Moon from "@lucide/svelte/icons/moon";
import Pause from "@lucide/svelte/icons/pause";
import Play from "@lucide/svelte/icons/play";
import Plus from "@lucide/svelte/icons/plus";
import SettingsIcon from "@lucide/svelte/icons/settings";
import Sparkles from "@lucide/svelte/icons/sparkles";
import SpellCheck from "@lucide/svelte/icons/spell-check";
import Redo2 from "@lucide/svelte/icons/redo-2";
import Replace from "@lucide/svelte/icons/replace";
import Undo2 from "@lucide/svelte/icons/undo-2";
import type { Component } from "svelte";
import { redoText, undoText } from "./book/editor.ts";
import { saveText } from "./book/state.svelte.ts";
import { app, change, guard, isKey, w } from "./app.svelte.ts";
import { cleanOnly, newBook, openOther, trySamples } from "./files.ts";
import { setPaused, show, titleOf } from "./library.ts";
import { GROUPS } from "./options.ts";
import { openBook } from "./review/book.ts";
import { nextDoubt } from "./review/checks.ts";
import { leave } from "./pages/change.ts";
import { redo, undo } from "./review/edit.ts";
import { r, saveTyping } from "./review/state.svelte.ts";
import { t } from "./team/team.svelte.ts";
import Users from "@lucide/svelte/icons/users";

export type Action = { name: string; icon: Component; run: () => unknown; keys?: string };

/** Shows another screen. What was typed is saved first. */
export const go = guard(async (screen: typeof app.screen, group?: string) => {
  if (!["library", "settings"].includes(screen) && !app.open) return;
  await saveTyping();
  await saveText();
  if (app.screen === "pages" && screen !== "pages") await leave();
  if (group) app.group = group;
  app.screen = screen;
});

/** Back and on, on the screen that is shown. The text of the book has steps of its own. */
export const takeBack = () => (app.screen === "book" ? undoText() : undo());
export const doAgain = () => (app.screen === "book" ? redoText() : redo());

export const otherLanguage = guard(async () => {
  await saveTyping();
  await change({ language: app.settings.language === "ar" ? "en" : "ar" });
});

const isDark = () =>
  app.settings.colours === "dark" || (app.settings.colours === "system" && matchMedia("(prefers-color-scheme: dark)").matches);

export function actions(): Action[] {
  const { open, library } = app;
  const all: (Action | false | null | undefined)[] = [
    { name: w("newBook"), icon: Plus, run: newBook, keys: "Ctrl N" },
    { name: w("library"), icon: LibraryIcon, run: () => go("library"), keys: "Ctrl 1" },
    open && { name: `${w("pages")}: ${open.title}`, icon: Files, run: () => go("pages"), keys: "Ctrl 2" },
    open && { name: `${w("review")}: ${open.title}`, icon: SpellCheck, run: () => go("review"), keys: "Ctrl 3" },
    open && { name: w("nextDoubt"), icon: SpellCheck, run: () => go("review").then(() => nextDoubt()), keys: "F8" },
    open && { name: w("replace"), icon: Replace, run: () => go("review").then(() => (r.panel = { kind: "replace" })), keys: "Ctrl F" },
    open && { name: `${w("book")}: ${open.title}`, icon: BookType, run: () => go("book"), keys: "Ctrl 4" },
    open && { name: `${w("export")}: ${open.title}`, icon: FileDown, run: () => go("export"), keys: "Ctrl 5" },
    open && { name: w("undo"), icon: Undo2, run: takeBack, keys: "Ctrl Z" },
    open && { name: w("redo"), icon: Redo2, run: doAgain, keys: "Ctrl Y" },
    open && { name: w(t.team ? "team" : "shareTitle"), icon: Users, run: () => (t.panel = "team") },
    { name: w("joinTeam"), icon: Users, run: () => (t.panel = "join") },
    { name: w("cleanOnly"), icon: Sparkles, run: cleanOnly },
    { name: w("openOther"), icon: FolderOpen, run: openOther, keys: "Ctrl O" },
    !!library?.queue.books.length && !library.queue.paused && { name: w("pause"), icon: Pause, run: () => setPaused(true) },
    library?.queue.paused && { name: w("goOnReading"), icon: Play, run: () => setPaused(false) },
    { name: w("openFolder"), icon: FolderOpen, run: () => show(null) },
    { name: w("helpTitle"), icon: CircleQuestionMark, run: () => (app.help = true), keys: "F1" },
    { name: w("showAround"), icon: CircleQuestionMark, run: () => go("library").then(() => (app.tour = true)) },
    { name: w("trySamples"), icon: FileDown, run: trySamples },
    { name: w("otherLanguage"), icon: Languages, run: otherLanguage },
    { name: `${w("setColours")}: ${w(isDark() ? "coloursLight" : "coloursDark")}`, icon: Moon, run: guard(() => change({ colours: isDark() ? "light" : "dark" })) },
    ...GROUPS.map(({ id, name, icon }) => ({ name: `${w("settings")}: ${w(name)}`, icon: icon ?? SettingsIcon, run: () => go("settings", id) })),
    ...(library?.books ?? []).filter((b) => b.book).map((b) => ({ name: titleOf(b), icon: BookOpen, run: () => openBook(b.path) })),
  ];
  return all.filter((a) => a) as Action[];
}

/** The keys that work on every screen. */
export function onKey(e: KeyboardEvent) {
  if (document.querySelector("dialog[open]")) return;
  if (e.key === "F1") {
    e.preventDefault();
    app.help = true;
  }
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
  const run = isKey(e, "k") ? () => (app.finder = true)
    : isKey(e, "n") ? newBook
    : isKey(e, "o") ? openOther
    : e.code === "Digit1" ? () => go("library")
    : e.code === "Digit2" ? () => go("pages")
    : e.code === "Digit3" ? () => go("review")
    : e.code === "Digit4" ? () => go("book")
    : e.code === "Digit5" || (e.code === "KeyS" && app.screen !== "export") ? () => go("export")
    : e.code === "Comma" ? () => go("settings")
    : null;
  if (!run) return;
  e.preventDefault();
  run();
}
