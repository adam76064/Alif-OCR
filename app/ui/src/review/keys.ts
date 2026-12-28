// The keys of the review.

import { app, isKey } from "../app.svelte.ts";
import { asksForMenu } from "../menu.ts";
import { hasBold, format, redo, setDone, undo } from "./edit.ts";
import { rightBlock, stepBlock } from "./blocks.ts";
import { nextDoubt } from "./checks.ts";
import { menuByKey } from "./menus.ts";
import { info, isTyping, r, turnTo } from "./state.svelte.ts";
import { choose, keepWord } from "./words.ts";

export function onKey(e: KeyboardEvent) {
  if (app.screen !== "review" || !r.page || e.defaultPrevented || document.querySelector("dialog[open]")) return;
  if (asksForMenu(e)) return menuByKey(e);
  const run = e.altKey && !e.ctrlKey && !e.metaKey ? number(e) : e.ctrlKey || e.metaKey ? withCtrl(e) : plain(e);
  if (!run) return;
  e.preventDefault();
  run();
}

/** Alt and a digit choose a word; without Alt it works word by word. Block by block, Alt turns the blocks too. */
function number(e: KeyboardEvent) {
  if (r.view === "blocks" && (e.key === "PageDown" || e.key === "PageUp")) return () => stepBlock(e.key === "PageDown" ? 1 : -1);
  const digit = e.code.match(/^(?:Digit|Numpad)(\d)$/)?.[1];
  if (digit === undefined) return null;
  return digit === "0" ? () => keepWord() : () => choose(Number(digit));
}

function plain(e: KeyboardEvent) {
  if (e.key === "F8") return () => nextDoubt();
  if (e.key === "Escape" && r.marking) return () => (r.marking = null);
  if (e.key === "Escape" && r.open) return () => (r.open = false);
  const target = e.target as HTMLElement;
  if (r.view !== "words" || target.matches("input, select, textarea")) return null;
  if (e.key === "Enter") return target.matches("button") ? null : () => keepWord();
  // Whoever begins to write goes on in the field.
  if (/^[\p{L}\p{M}]$/u.test(e.key)) document.querySelector<HTMLInputElement>("#single input")?.select();
  return number(e);
}

function withCtrl(e: KeyboardEvent) {
  if (e.altKey) return null;
  if (e.key === "Enter" && r.view === "blocks" && !(e.target as HTMLElement).matches("input, select")) return () => rightBlock();
  if (e.key === "PageDown") return () => turnTo(1);
  if (e.key === "PageUp") return () => turnTo(-1);
  if (isKey(e, "z")) {
    // What is being typed is taken back by the field itself.
    if (isTyping()) return null;
    return e.shiftKey ? () => redo() : () => undo();
  }
  if (e.shiftKey) return null;
  if (isKey(e, "y")) return () => redo();
  if (isKey(e, "f")) return () => (r.panel = { kind: "replace" });
  if (isKey(e, "d")) return () => info()?.engine && setDone(!info()!.done);
  if (isKey(e, "b") && r.line !== null) return () => format({ bold: !hasBold() });
  return null;
}
