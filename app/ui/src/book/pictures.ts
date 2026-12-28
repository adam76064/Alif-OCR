// The pictures in the text of the book, and what is pasted into it.

import { invoke } from "@tauri-apps/api/core";
import * as dialog from "@tauri-apps/plugin-dialog";
import type { Node } from "prosemirror-model";
import { app, guard, toast, w } from "../app.svelte.ts";
import { ask } from "../describe.svelte.ts";
import { PICTURES } from "../files.ts";
import { ownPicture, partOf, r, reload, show } from "../review/state.svelte.ts";
import type { Line } from "../review/spots.ts";
import { describe, sameLine } from "./commands.ts";
import { schema } from "./schema.ts";
import { editor, saveText } from "./state.svelte.ts";

export const addressOf = ({ attrs: { page, place, better } }: Node) => (better ? ownPicture(better) : partOf(page, place));

/** The pictures nobody has said anything about yet, each once. */
export function undescribed(doc: Node): number[] {
  const seen = new Set<number>();
  const out: number[] = [];
  doc.forEach((node, pos) => {
    if (node.type !== schema.nodes.picture || node.attrs.description || seen.has(node.attrs.line)) return;
    if (node.attrs.line !== null) seen.add(node.attrs.line);
    out.push(pos);
  });
  return out;
}

/** Asks what a picture shows. Tells whether the person answered. */
export async function describeAt(pos: number, left = 0): Promise<"said" | "later" | null> {
  const { view } = editor;
  const node = view?.state.doc.nodeAt(pos);
  if (!view || node?.type !== schema.nodes.picture) return null;
  (view.nodeDOM(pos) as HTMLElement | null)?.scrollIntoView({ block: "center" });
  const said = await ask({ picture: addressOf(node), now: node.attrs.description, left });
  if (editor.view !== view) return null;
  // The text cannot be changed while the question is open, so the place is still right.
  if (said && said !== "later") describe(pos, said.description)(view.state, view.dispatch);
  view.focus();
  return said && (said === "later" ? said : "said");
}

/** Asks about every picture without a description, one after the other. */
export const describeAll = guard(async () => {
  // Descriptions do not move anything, so a place says which picture it is.
  const later = new Set<number>();
  for (;;) {
    const all = editor.view ? undescribed(editor.view.state.doc).filter((pos) => !later.has(pos)) : [];
    if (!all.length) return later.size ? undefined : toast(w("describedAll"));
    const done = await describeAt(all[0], all.length - 1);
    if (!done) return;
    if (done === "later") later.add(all[0]);
  }
});

// ---- the picture itself

/** Shows the picture that is kept with the page now. This is no step of the text, so the text cannot take it back. */
async function follow(page: number, line: number) {
  await reload([page]);
  const { lines } = await invoke<{ lines: Line[] }>("page", { id: page });
  const now = lines.find((l) => l.id === line);
  const { view } = editor;
  if (!view || !now) return;
  const { better, bbox } = now;
  const shape = better ? better.height / better.width : (bbox.y1 - bbox.y0) / (bbox.x1 - bbox.x0);
  const { tr } = view.state;
  for (const pos of sameLine(tr.doc, line)) tr.setNodeAttribute(pos, "better", better?.id ?? null).setNodeAttribute(pos, "shape", shape);
  view.dispatch(tr.setMeta("addToHistory", false));
}

export const pictureFromFile = guard(async ({ attrs: { page, line } }: Node) => {
  const file = await dialog.open({ filters: [{ name: w("picture"), extensions: PICTURES }] });
  if (!file) return;
  await saveText();
  await invoke("better_picture", { id: line, file });
  await follow(page, line);
});

export const pictureAsPrinted = guard(async ({ attrs: { page, line } }: Node) => {
  await saveText();
  await invoke("picture_as_printed", { id: line });
  await follow(page, line);
});

/** Goes to the page of the scan a picture is on. */
export const toItsPage = guard(async ({ attrs: { page, line } }: Node) => {
  if (!r.book?.pages.some((p) => p.id === page)) return;
  await saveText();
  await show(page, line);
  app.screen = "review";
});

// ---- cutting, copying and pasting from the menu

export function toClipboard(command: "cut" | "copy") {
  editor.view?.focus();
  document.execCommand(command);
}

type Copied = { html: string | null; text: string | null };
export const paste = guard(async () => {
  const { html, text } = await invoke<Copied>("copied_text");
  const { view } = editor;
  if (!view) return;
  view.focus();
  if (html) view.pasteHTML(html);
  else if (text) view.pasteText(text);
});
export const pastePlain = guard(async () => {
  const { text } = await invoke<Copied>("copied_text");
  const { view } = editor;
  if (!view || !text) return;
  view.focus();
  view.pasteText(text);
});
