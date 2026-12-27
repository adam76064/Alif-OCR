// Saves the open book as a file of another kind.

import { invoke } from "@tauri-apps/api/core";
import { guard, w } from "../app.svelte.ts";
import { ask } from "../consent.js";
import { pickTarget } from "../files.ts";
import { unread } from "./book.ts";
import { r, reload, saveTyping, say } from "./state.svelte.ts";

// The font of a Word file when none is like the book.
const USUAL_FONT = "Times New Roman";
type Fonts = { names: string[]; closest: string | null; chosen: string | null };

/** The font for the Arabic text of a Word or EPUB file, or undefined when the person changes their mind. */
async function pickFont(): Promise<string | null | undefined> {
  say(w("findingFont"));
  const { names, closest, chosen } = await invoke<Fonts>("fonts").finally(() => say(null));
  const list = document.getElementById("font") as HTMLSelectElement;
  const like = new Option(closest ? w("fontLike", closest) : w("fontUnlike", USUAL_FONT), "");
  const others = [...new Set([USUAL_FONT, ...names, ...(chosen ? [chosen] : [])])].sort((a, b) => a.localeCompare(b));
  const here = (name: string) => name === USUAL_FONT || names.includes(name);
  list.replaceChildren(like, ...others.map((name) => new Option(here(name) ? name : w("fontGone", name), name)));
  list.value = chosen ?? "";
  if (!(await ask(document.getElementById("fonts")))) return undefined;
  if (list.value !== (chosen ?? "")) await invoke("set_font", { name: list.value || null });
  return list.value || closest;
}

export const save = guard(async () => {
  if (!r.book) return;
  await saveTyping();
  const path = await pickTarget(r.book.path.replace(/\.alif$/, ""));
  if (!path) return;
  const font = /\.(docx|epub)$/i.test(path) ? await pickFont() : null;
  if (font === undefined) return;
  await invoke("export", { path, font });
  await reload([]);
  const missing = unread() + r.book.pages.filter((p) => p.error).length;
  say(missing ? w("savedPart", path, missing) : w("savedTo", path));
});
