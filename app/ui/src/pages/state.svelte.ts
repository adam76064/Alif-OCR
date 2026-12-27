// What the pages screen shows. The page on its bench is the page of the review.

import { info, r, type PageInfo } from "../review/state.svelte.ts";
import { type Shape } from "./shape.ts";

export type Tool = "split" | "straighten" | "crop" | "clean";
export type Scope = "this" | "chosen" | "other" | "all";
/** What was changed on the bench and not used yet. `cut` is where the scan is to be cut. */
type Draft = { id: number; tool: Tool; shape: Shape; cut: number | null };

class Pages {
  /** The chosen pages; the last one is on the bench. */
  picked = $state.raw<number[]>([]);
  /** Where a choice with Shift begins. */
  from = $state<number | null>(null);
  tool = $state<Tool>("straighten");
  scope = $state<Scope>("this");
  draft = $state.raw<Draft | null>(null);
  original = $state(false);
}
export const p = new Pages();

export const pages = () => r.book?.pages ?? [];
/** The page on the bench. */
export const shown = (): PageInfo | undefined => info();

/** The chosen pages in their order. The one on the bench always counts. */
export function picked(): number[] {
  const here = r.page?.id;
  if (here === undefined || !p.picked.includes(here)) return here === undefined ? [] : [here];
  return pages().filter((page) => p.picked.includes(page.id)).map((page) => page.id);
}

export const draft = () => (p.draft?.id === r.page?.id ? p.draft : null);
/** The shape of the page on the bench, with what was changed there. */
export const shapeNow = (): Shape | undefined => draft()?.shape ?? shown()?.shape;

/** The pages a change is for. */
export function scoped(): number[] {
  const all = pages();
  const here = all.findIndex((page) => page.id === r.page?.id);
  if (p.scope === "all") return all.map((page) => page.id);
  if (p.scope === "other") return all.filter((_, i) => (i - here) % 2 === 0).map((page) => page.id);
  return p.scope === "chosen" ? picked() : [r.page!.id];
}

/** Pages that seem to lie on their side, and that nobody said are right. */
export const onSide = () => pages().filter((page) => page.sideways && !page.settled.includes("sideways")).map((page) => page.id);
