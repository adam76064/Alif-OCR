// The keys of the pages screen.

import { app, isKey } from "../app.svelte.ts";
import { redo, undo } from "../review/edit.ts";
import { r } from "../review/state.svelte.ts";
import { drop, moveBy, pickAll, remove, step } from "./change.ts";
import { draft } from "./state.svelte.ts";

export function onKey(e: KeyboardEvent) {
  if (!r.page || r.busy || e.defaultPrevented || document.querySelector("dialog[open]")) return;
  const target = e.target as HTMLElement;
  const run = target.matches("select, input:not([type=range])") ? null : e.ctrlKey || e.metaKey ? withCtrl(e) : plain(e, target);
  if (!run) return;
  e.preventDefault();
  run();
}

function withCtrl(e: KeyboardEvent) {
  if (e.altKey) return null;
  if (isKey(e, "z")) return e.shiftKey ? redo : undo;
  if (e.shiftKey) return null;
  if (isKey(e, "y")) return redo;
  if (isKey(e, "a")) return pickAll;
  return null;
}

function plain(e: KeyboardEvent, target: HTMLElement) {
  if (e.key === "Escape" && draft()) return drop;
  // The bench has its own use for the other keys.
  const list = target.closest<HTMLElement>("#thumbs");
  if (!list && target !== document.body) return null;
  if (e.key === "Delete" || e.key === "Backspace") return remove;
  const by = arrow(e.key, list ?? document.querySelector<HTMLElement>("#thumbs")!);
  if (!by) return null;
  if (e.altKey) return () => moveBy(by > 0 ? 1 : -1);
  return () => step(by, e.shiftKey);
}

/** How many pages an arrow key goes on. Up and down go to the row above and below. */
function arrow(key: string, list: HTMLElement) {
  const onwards = document.documentElement.dir === "rtl" ? "ArrowLeft" : "ArrowRight";
  if (key === "ArrowLeft" || key === "ArrowRight") return key === onwards ? 1 : -1;
  const row = getComputedStyle(list).gridTemplateColumns.split(" ").length;
  return { ArrowDown: row, ArrowUp: -row }[key] ?? 0;
}
