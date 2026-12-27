// What can be done with one word.

import { invoke } from "@tauri-apps/api/core";
import { app, toast, w } from "../app.svelte.ts";
import { changes, inTurn, r, reload, saveTyping, wordNow } from "./state.svelte.ts";
import { choicesFor, withWord } from "./spots.ts";
import { toNextDoubt } from "./checks.ts";

/** The other words offered for the chosen one. */
export function choices(): string[] {
  const now = wordNow();
  return now && app.settings.suggest ? choicesFor(now.line, now.spot).slice(0, 9) : [];
}

/** Puts a text in the place of the chosen word, which settles it, and goes on. */
async function put(text: string) {
  const now = wordNow();
  if (!now) return;
  const { line, spot } = now;
  if (text !== spot.text || spot.doubt) {
    await saveTyping();
    // A word that was typed by hand is none of those that were read.
    await invoke("settle_word", { id: line.id, word: spot.read ?? 0xffffffff, text: withWord(line, spot, text).trim() });
    const page = r.page!.id;
    await reload();
    changes.tell([page]);
  }
  if (spot.doubt && (app.settings.go_on || r.view === "words")) await toNextDoubt();
}

export const putWord = inTurn((text: string) => put(text.replace(/\s+/g, " ").trim()));
/** Takes one of the words offered, counted from 1. Nothing happens for a number without a word. */
export const choose = inTurn(async (n: number) => {
  const word = choices()[n - 1];
  if (word) await put(word);
});
export const keepWord = inTurn(async () => {
  const now = wordNow();
  if (now) await put(now.spot.text);
});

/** Adds the chosen word to the person's own dictionary. */
export const learn = inTurn(async () => {
  const now = wordNow();
  if (!now) return;
  await saveTyping();
  await invoke("learn", { word: now.spot.text });
  await reload();
  toast(w("learned"));
  if (now.spot.doubt && (app.settings.go_on || r.view === "words")) await toNextDoubt();
});
