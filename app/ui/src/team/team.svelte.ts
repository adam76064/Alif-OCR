// The team of the open book: who is in it, who works on which page, and what can be asked of it.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import * as dialog from "@tauri-apps/plugin-dialog";
import { app, guard, toast, w, watch } from "../app.svelte.ts";
import { lookAgain } from "../review/checks.ts";
import { changes, r, reload, sync } from "../review/state.svelte.ts";

type Hold = { by: number; until: number; away: boolean; reading: boolean };
type Head = { page: number; version: number; by: number; at: number; hold: Hold | null; reviews: number[] };
export type Member = { id: number; name: string; role: "leader" | "reviewer"; standing: "waiting" | "in" | "out"; pages: number[]; online: boolean };
type About = { title: string; tongue: string; order: number[]; reviews: number };
export type View = {
  standing: "offline" | "waiting" | "in" | { refused: string };
  you: number | null;
  about: About;
  members: Member[];
  heads: Record<number, Head>;
  /** What to add to the keeper's time to get the time of this computer. */
  ahead: number;
  unsent: number;
  complete: boolean;
  trouble: string | null;
};
export type Team = {
  /** `null` for a copy whose team is not known on this computer. */
  view: View | null;
  how: "near" | "online" | "cloud" | "guest" | null;
  code: string | null;
  invitation: string | null;
  needed: { name: string; pages: number }[];
  late: { id: number; page: number; at: number }[];
};
export type Entry = { entry: number; by: number; at: number; what: string };

class Shared {
  team = $state.raw<Team | null>(null);
  /** The time, for holds that run out. */
  now = $state(Date.now());
  panel = $state.raw<"team" | "join" | "history" | { late: number } | null>(null);
}
export const t = new Shared();

// ---- who and what

export const view = () => t.team?.view ?? null;
export const me = () => view()?.members.find((m) => m.id === view()?.you) ?? null;
export const leads = () => me()?.role === "leader";
/** Whether the pages of the book as sheets of paper are somebody else's to change. */
export const isGuest = () => Boolean(t.team && !leads());
export const nameOfMember = (id: number) => view()?.members.find((m) => m.id === id)?.name ?? "…";
export const people = () => view()?.members.filter((m) => m.standing === "in") ?? [];
export const asking = () => (leads() ? view()!.members.filter((m) => m.standing === "waiting") : []);
export const isOut = () => typeof view()?.standing === "object";

function holdOf(page: number): Hold | null {
  const now = view();
  const hold = now?.heads[page]?.hold;
  return hold && hold.until + now!.ahead > t.now ? hold : null;
}
/** The person whose turn it is on a page, unless that is this one. */
export function holder(page: number): { name: string; reading: boolean } | null {
  const hold = holdOf(page);
  return hold && hold.by !== view()!.you ? { name: nameOfMember(hold.by), reading: hold.reading } : null;
}
const isMine = (page: number) => holdOf(page)?.by === view()?.you;
/** The pages a person took along for work without a connection. */
export const along = () => (r.book?.pages ?? []).filter((p) => isMine(p.id) && holdOf(p.id)!.away).map((p) => p.id);
/** The page somebody works on now. */
export const pageOf = (member: number) => r.book?.pages.findIndex((p) => { const hold = holdOf(p.id); return hold?.by === member && !hold.reading && !hold.away; }) ?? -1;

const isOthers = (page: number) => Boolean(me() && !leads() && me()!.pages.length && !me()!.pages.includes(page));
/** Whether others work on a page, so that this person goes on elsewhere. */
export const isTaken = (page: number) => Boolean(view() && (holder(page) || isOthers(page)));
/** Why this person cannot change a page now, in words. */
export function closed(page = r.page?.id): string | null {
  if (!t.team || page === undefined) return null;
  const now = view();
  if (!now || isOut()) return w("teamCopy");
  const other = holder(page);
  if (other) return w(other.reading ? "teamReads" : "teamHas", other.name);
  if (isOthers(page)) return w("teamNotYours");
  return now.standing === "in" || isMine(page) ? null : w("teamCannotNow");
}
export const reviewsOf = (page: number) => view()?.heads[page]?.reviews ?? [];
/** Whether a page that somebody found right waits for this person to find it right too. */
export const wantsSecond = (page: number) => {
  const now = view();
  const found = reviewsOf(page);
  return Boolean(now && now.you !== null && found.length && found.length < now.about.reviews && !found.includes(now.you));
};

/** Whether everybody who has to check a page found it right. */
export const isChecked = (page: { id: number; done: boolean }) => {
  const found = reviewsOf(page.id).length;
  return page.done && !(found && found < (view()?.about.reviews ?? 1));
};

// ---- following it

let asked = 0;
export const refreshTeam = watch(async () => {
  const mine = ++asked;
  const { path } = r.book ?? {};
  const team = path ? await invoke<Team | null>("team") : null;
  if (mine === asked && r.book?.path === path) t.team = team;
  t.now = Date.now();
});
export function forgetTeam() {
  asked++;
  t.team = null;
  if (t.panel !== "join") t.panel = null;
}

let soon: ReturnType<typeof setTimeout> | undefined;
const changed = new Set<number>();
/** Takes over pages that others changed. Many can come at once. */
const takeIn = watch(async () => {
  soon = undefined;
  const pages = [...changed];
  changed.clear();
  if (!r.book) return;
  await sync();
  // Its name can come from the team too.
  if (r.book && app.open) app.open.title = r.book.title;
  if (r.page && pages.includes(r.page.id)) await reload();
  if (pages.length) lookAgain(pages);
});

export function followTeam() {
  const path = (p: string) => p === r.book?.path;
  listen<string>("team", ({ payload }) => path(payload) && refreshTeam());
  listen<{ path: string; pages: number[] }>("team_pages", ({ payload }) => {
    if (!path(payload.path)) return;
    payload.pages.forEach((p) => changed.add(p));
    soon ??= setTimeout(takeIn, 200);
    refreshTeam();
  });
  setInterval(() => t.team && (t.now = Date.now()), 10000);
  // The page is taken with the first letter, before the first change is saved.
  changes.begin = (page) => {
    if (t.team && !isMine(page)) watch(() => invoke("hold_page", { id: page }))();
  };
}

// ---- asking

export const ask = <T = unknown>(what: object | string) => invoke<T>("ask_team", { ask: what });
const act = <A extends unknown[]>(work: (...values: A) => unknown) =>
  guard(async (...values: A) => {
    await work(...values);
    await refreshTeam();
  });

export const accept = act((member: number) => ask({ accept: { member } }));
export const removeMember = act((member: number) => ask({ remove: { member } }));
export const assign = act((member: number, pages: number[]) => ask({ assign: { member, pages } }));
export const setReviews = act((reviews: number) => ask({ set_about: { about: { ...view()!.about, reviews } } }));
export const newInvitation = act(() => invoke("new_invitation"));
export const takeAlong = act(async (pages: number[]) => {
  const { given } = await ask<{ given: number[] }>({ hold: { pages, away: true } });
  toast(given.length < pages.length ? w("alongSome", given.length, pages.length) : w("alongDone", given.length));
});
export const giveBack = act(() => ask({ release: { pages: along() } }));
export const takeBackAll = act(async (member: number) => {
  const { taken_back: { back, left } } = await ask<{ taken_back: { back: number; left: number[] } }>({ take_back: { member } });
  toast(w("tookBack", back, left.length));
});
export const restoreVersion = act((page: number, entry: number) => ask({ restore: { page, entry } }));
export const leaveTeam = act(async () => {
  await invoke("leave_team");
  t.panel = null;
});

/** Gives the files the pages of the book come from. Only their text came from the team. */
export async function takeFiles(files: string[]) {
  const strange = await invoke<string[]>("give_team_files", { files });
  await refreshTeam();
  await reload([]);
  if (strange.length) toast(w("filesStrange", strange.join(w("comma"))));
}
export const giveFiles = guard(async () => {
  const files = await dialog.open({ multiple: true });
  if (files) await takeFiles(files);
});

export const copy = guard(async (text: string) => {
  await navigator.clipboard.writeText(text);
  toast(w("copied"));
});

/** A time as people say it: only the hour for today. */
export function timeOf(at: number) {
  const date = new Date(at);
  const today = date.toDateString() === new Date().toDateString();
  return date.toLocaleString(`${app.settings.language ?? "en"}-u-nu-latn`, today ? { timeStyle: "short" } : { dateStyle: "medium", timeStyle: "short" });
}
