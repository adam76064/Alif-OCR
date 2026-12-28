// What there is to look at in the book, and how to get from one thing to the next.

import { invoke } from "@tauri-apps/api/core";
import { app, watch } from "../app.svelte.ts";
import { setHadiths } from "../consent.js";
import { isTaken } from "../team/team.svelte.ts";
import { at, changes, goTo, info, inTurn, r, saveTyping, show, spots, type Checks, type Hadith, type KnownVerse, type PageInfo } from "./state.svelte.ts";

export const KINDS = ["verse", "hadith", "poem", "table", "note", "hard"] as const;
export type Kind = (typeof KINDS)[number];
export type Finding = { kind: Kind; name: string; line: number | null };

/** What nobody has looked at yet on a page. Nothing once the page was found right. */
export function findings(page: PageInfo): Finding[] {
  const checks = r.checks[page.id];
  if (page.done || !page.engine || !checks) return [];
  const some = (kind: Kind, lines: number[]) => [...new Set(lines)].map((line) => ({ kind, name: `${kind}:${line}`, line }));
  const hard = checks.turned || (checks.hard && !page.wanted && app.settings.offer);
  return [
    ...(hard ? [{ kind: "hard" as const, name: "hard", line: null }] : []),
    // A verse that is just as in the Quran needs no one.
    ...some("verse", checks.verses.filter((v) => v.wrong || v.corrected).map((v) => v.line)),
    ...some("hadith", (r.hadiths[page.id] ?? []).map(([line]) => line)),
    ...some("poem", checks.poems),
    ...some("table", checks.tables),
    ...some("note", checks.notes),
  ].filter((f) => !page.settled.includes(f.name));
}

let looking = 0;

/** Looks over the pages that nobody looked over yet, the one that is shown first. */
export const lookOver = watch(async () => {
  const mine = ++looking;
  const { path, pages } = r.book!;
  const still = () => mine === looking && r.book?.path === path;
  const here = r.page?.id;
  const read = pages.filter((p) => p.engine).map((p) => p.id).sort((a, b) => Number(b === here) - Number(a === here));
  const left = read.filter((id) => !r.checks[id]);
  while (left.length) {
    const found = await invoke<[number, Checks][]>("checks", { ids: left.splice(0, left.includes(here!) ? 1 : 20) });
    if (!still()) return;
    r.checks = { ...r.checks, ...Object.fromEntries(found) };
  }
  for (const id of read.filter((id) => !r.poems[id] && r.checks[id]?.poems.length)) {
    const found = await invoke<[number, KnownVerse][]>("known_verses", { id });
    if (!still()) return;
    r.poems = { ...r.poems, [id]: found };
  }
  if (!app.settings.hadiths) return;
  for (const id of read.filter((id) => !r.hadiths[id])) {
    const found = await hadithsOn(id);
    if (!found || !still()) return;
    r.hadiths = { ...r.hadiths, [id]: found };
  }
});

async function hadithsOn(id: number): Promise<[number, Hadith][] | null> {
  try {
    return await invoke("hadiths", { id });
  } catch (e) {
    if (!/^the hadith file/.test(String(e))) throw e;
    await setHadiths(true, true);
    return null;
  }
}

/** Looks over some pages again, because their text changed. */
export function lookAgain(pages: number[]) {
  const without = <T>(all: Record<number, T>) => Object.fromEntries(Object.entries(all).filter(([id]) => !pages.includes(Number(id))));
  r.checks = without(r.checks);
  r.hadiths = without(r.hadiths);
  r.poems = without(r.poems);
  lookOver();
}
changes.tell = lookAgain;

/** Looks up the verses again, because the collections changed. */
export function lookForPoems() {
  r.poems = {};
  if (r.book) lookOver();
}

/** Goes to the next thing of a kind, in this page after the chosen line, or in a later one. */
export const hunt = inTurn(async (kind: Kind) => {
  await saveTyping();
  const { pages } = r.book!;
  const here = at();
  const place = (line: number | null) => r.page!.lines.findIndex((l) => l.id === line);
  const mine = (p: PageInfo) => (isTaken(p.id) ? [] : findings(p)).filter((f) => f.kind === kind);
  const later = mine(pages[here]).find((f) => place(f.line) > place(r.line));
  if (r.view === "words") r.view = "side";
  if (later) return goTo(later.line!);
  const page = [...pages.slice(here + 1), ...pages.slice(0, here + 1)].find((p) => mine(p).length);
  if (!page) return;
  const [first] = mine(page);
  if (page.id !== r.page!.id) await show(page.id);
  if (first.line !== null) await goTo(first.line);
});

/** Goes to the next word in doubt after the chosen one, in this page or a later one. */
export async function toNextDoubt() {
  await saveTyping();
  const { pages } = r.book!;
  const inPage = (from: number, after: number) => {
    for (const line of r.page!.lines.slice(from)) {
      const word = spots(line).findIndex((s, k) => s.doubt && (line.id !== r.line || k > after));
      if (word >= 0) return { line: line.id, word };
    }
  };
  const now = Math.max(0, r.page!.lines.findIndex((l) => l.id === r.line));
  let found = info()?.done || isTaken(r.page!.id) ? undefined : inPage(now, r.word ?? -1);
  const here = at();
  for (const page of [...pages.slice(here + 1), ...pages.slice(0, here + 1)]) {
    if (found) break;
    if (!page.doubts || isTaken(page.id)) continue;
    if (page.id !== r.page!.id) await show(page.id);
    r.line = null;
    found = inPage(0, -1);
  }
  if (found) await goTo(found.line, found.word);
}
export const nextDoubt = inTurn(toNextDoubt);

export const doubtsLeft = () => r.book?.pages.reduce((sum, p) => sum + (isTaken(p.id) ? 0 : p.doubts), 0) ?? 0;
