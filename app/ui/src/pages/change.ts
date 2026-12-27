// Everything the pages screen changes in the book.

import { invoke } from "@tauri-apps/api/core";
import { app, toast, w, type Steps } from "../app.svelte.ts";
import { lookAgain } from "../review/checks.ts";
import { undo } from "../review/edit.ts";
import { info, inTurn, longer, r, saveTyping, show, sync } from "../review/state.svelte.ts";
import { followTilt, isWhole, partSize, type Shape, type Size } from "./shape.ts";
import { draft, onSide, p, pages, picked, scoped, shapeNow, type Tool } from "./state.svelte.ts";

// Most of what this does is done in turn, so what it calls must not wait for its turn again.

async function change(command: string, args: object) {
  await saveTyping();
  const before = new Map(pages().map((page) => [page.id, page.engine]));
  await invoke(command, { ...args });
  await sync();
  const changed = pages().filter((page) => before.has(page.id) && before.get(page.id) !== page.engine).map((page) => page.id);
  if (changed.length) lookAgain(changed);
  return changed.length;
}

/** Tells that pages lost their text for now, as they looked different when it was read. */
function tellReading(count: number) {
  if (count) toast(w("readAgainSoon", count), undo);
}

// ---- choosing

/** Puts a page on the bench. What was changed on the one before is used for it first. */
async function put(id: number) {
  if (id === r.page?.id) return;
  await useDraft();
  p.original = false;
  if (info(id)) await show(id);
}

/** Chooses a page: alone, together with others, or everything up to it. */
export const pick = inTurn(async (id: number, how: "alone" | "also" | "upTo" = "alone") => {
  const ids = pages().map((page) => page.id);
  const before = picked();
  if (how === "also") {
    const without = before.filter((page) => page !== id);
    const off = before.includes(id) && without.length > 0;
    p.picked = off ? without : [...without, id];
    p.from = id;
    return put(off ? (without.includes(r.page!.id) ? r.page!.id : without.at(-1)!) : id);
  }
  if (how === "alone" || p.from === null || !ids.includes(p.from)) p.from = how === "alone" ? id : r.page!.id;
  const ends = [ids.indexOf(p.from), ids.indexOf(id)].sort((a, b) => a - b);
  p.picked = ids.slice(ends[0], ends[1] + 1);
  await put(id);
});

export const pickAll = () => (p.picked = pages().map((page) => page.id));
export const pickOnSide = inTurn(async () => {
  p.picked = onSide();
  await put(p.picked[0]);
});

/** Goes to the page beside the one on the bench. */
export function step(by: number, more: boolean) {
  const all = pages();
  const next = all[all.findIndex((page) => page.id === r.page?.id) + by];
  if (next) return pick(next.id, more ? "upTo" : "alone");
}

// ---- order

/** Puts the chosen pages before another page, or at the end. */
export const moveTo = inTurn(async (before: number | null) => {
  const mine = picked();
  const rest = pages().map((page) => page.id).filter((id) => !mine.includes(id));
  const at = before === null ? rest.length : rest.indexOf(before);
  await change("set_order", { pages: [...rest.slice(0, at), ...mine, ...rest.slice(at)], out: [] });
});

/** Moves the chosen pages by one place. */
export function moveBy(by: 1 | -1) {
  const all = pages().map((page) => page.id);
  const mine = picked();
  const rest = all.filter((id) => !mine.includes(id));
  // The page they jump over.
  const over = by < 0 ? all[all.indexOf(mine[0]) - 1] : all.slice(all.indexOf(mine.at(-1)!) + 1)[0];
  if (over === undefined) return;
  return moveTo(by < 0 ? over : rest[rest.indexOf(over) + 1] ?? null);
}

export const remove = inTurn(async () => {
  const out = picked();
  if (out.length === pages().length) return toast(w("onePageAtLeast"));
  p.draft = null;
  await change("set_order", { pages: pages().map((page) => page.id), out });
  toast(w("pagesDeleted", out.length), undo);
});

export const turn = longer(async (quarters: number) => {
  await useDraft();
  tellReading(await change("turn", { ids: picked(), quarters }));
});

export const theyAreRight = inTurn(async () => {
  for (const id of onSide()) await invoke("settle_finding", { id, name: "sideways" });
  await sync();
});

// ---- the bench

export const drop = () => (p.draft = null);

/** Notes a change on the bench. It is used for the book with `use`, or on the way to another page. */
export function sketch(tool: Tool, part: Partial<Shape>, cut: number | null = null) {
  const shape = { ...shapeNow()!, ...part };
  // What ends where it began is no change.
  const same = cut === null && String(Object.values(shape)) === String(Object.values(info()!.shape));
  p.draft = same ? null : { id: r.page!.id, tool, shape, cut };
}

export function setTilt(scan: Size, tilt: number) {
  const shape = shapeNow()!;
  sketch("straighten", { tilt, crop: followTilt(shape.crop!, partSize(scan, shape), shape.tilt!, tilt) });
}

/** A page that is made flat is another picture, so its tilt and its edges are found anew. */
export const setFlat = longer(async (flat: boolean) => {
  const shape = shapeNow()!;
  const open = { ...shape, flat, tilt: null, crop: shape.crop?.join() === "0,0,1,1" ? shape.crop : null };
  sketch("straighten", await invoke<Shape>("find_shape", { id: r.page!.id, shape: open }));
});

/** Another tool begins with what the book has, so the change made with the last one is used first. */
export const takeTool = longer(async (tool: Tool) => {
  await useDraft();
  p.original = false;
  p.tool = tool;
});

/** Has the app find the tilt, the edges or the fold of the page. */
export const find = longer(async (scan: Size) => {
  const { id } = r.page!;
  const shape = shapeNow()!;
  if (p.tool === "split") {
    const cut = await invoke<number | null>("find_fold", { id });
    if (cut === null) toast(w("noFold"));
    else sketch("split", {}, cut);
    return;
  }
  const open = p.tool === "crop" ? { ...shape, crop: null } : { ...shape, tilt: null, crop: [0, 0, 1, 1] };
  const found = await invoke<Shape>("find_shape", { id, shape: open });
  if (p.tool === "crop") sketch("crop", { crop: found.crop });
  else setTilt(scan, found.tilt!);
});

/** What a tool changes on another page when it is used for several. */
function forOther(tool: Tool, of: Shape, other: Shape): Shape {
  if (tool === "crop") return { ...other, crop: of.crop };
  if (tool === "clean") return { ...other, whiten: of.whiten, specks: of.specks, black_white: of.black_white };
  // Every page leans in its own way, so each is straightened by itself, and its edges are found anew.
  const all = other.crop?.join() === "0,0,1,1";
  return { ...other, flat: of.flat, tilt: null, crop: all ? other.crop : null };
}

/** The steps for the pages a scan is cut into. The paper keeps its look. */
function stepsFor({ flat, whiten, specks, black_white }: Shape): Steps {
  const { straighten, trim } = app.settings.steps;
  return { split: true, flatten: flat, straighten, trim, whiten, specks, black_white };
}

async function useOn(ids: number[], tool: Tool, shape: Shape, cut: number | null) {
  if (tool === "split") return change("split_pages", { ids, cut, steps: stepsFor(shape) });
  const shapes = ids.map((id) => [id, id === r.page!.id ? shape : forOther(tool, shape, info(id)!.shape)]);
  return change("set_shapes", { shapes });
}

/** Uses what is left on the bench when another screen is shown. */
export const leave = longer(() => useDraft());

/** Uses what is still only on the bench, if there is something. */
async function useDraft() {
  const now = draft();
  p.draft = null;
  if (now && r.page) tellReading(await useOn([r.page.id], now.tool, now.shape, now.cut));
}

/** Uses the tool as it stands for the pages the person chose. */
export const use = longer(async (cut: number | null) => {
  const ids = scoped();
  const shape = shapeNow()!;
  p.draft = null;
  const again = await useOn(ids, p.tool, shape, cut);
  if (again) tellReading(again);
  else toast(w("usedFor", ids.length));
});

/** Makes one page again of a scan that was cut in two. */
export const join = longer(async () => {
  const shape = shapeNow()!;
  p.draft = null;
  tellReading(await useOn(scoped().filter((id) => !isWhole(info(id)!.shape)), "split", shape, null));
});

