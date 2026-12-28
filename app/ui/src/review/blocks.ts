// The work block by block: which blocks were found right, and going from one to the next.

import { invoke } from "@tauri-apps/api/core";
import { closed } from "../team/team.svelte.ts";
import { finishPage } from "./edit.ts";
import { isPicture } from "./spots.ts";
import { at, blockOf, changes, goTo, info, inTurn, linesOf, r, reload, saveTyping, show } from "./state.svelte.ts";

/** Whether a person found everything in a block right. */
export const isRight = (block: number): boolean =>
  Boolean(info()?.done) || linesOf(block).every((l) => (isPicture(l) ? r.seen.includes(l.id) : l.reviewed));

/** The next block nobody found right yet, after the last one from the first again. */
export function openBlock(after = -1): number | null {
  const all = r.page!.blocks.map((_, k) => k);
  return [...all.slice(after + 1), ...all.slice(0, after + 1)].find((k) => !isRight(k)) ?? null;
}

const goToBlock = (block: number) => goTo(linesOf(block)[0].id);

/** Goes to the block before or after, also over the edge of the page. */
export const stepBlock = inTurn(async (step: 1 | -1) => {
  await saveTyping();
  const next = (blockOf() ?? -1) + step;
  if (r.page!.blocks[next]) return goToBlock(next);
  const page = r.book!.pages[at() + step];
  if (!page) return;
  await show(page.id);
  const { length } = r.page!.blocks;
  if (length) await goToBlock(step > 0 ? 0 : length - 1);
});

/** Notes that the shown block is right and goes to the next one to check. After the last one the page is right too. */
export const rightBlock = inTurn(async () => {
  const block = blockOf();
  if (block === null || closed()) return;
  await saveTyping();
  const page = r.page!.id;
  if (!isRight(block)) {
    // A picture has nothing that could be noted with it.
    r.seen = [...r.seen, ...linesOf(block).filter(isPicture).map((l) => l.id)];
    const ids = linesOf(block).filter((l) => !isPicture(l) && !l.reviewed).map((l) => l.id);
    if (ids.length) {
      await invoke("format_lines", { ids, change: { reviewed: true } });
      await reload([page]);
      changes.tell([page]);
    }
  }
  const next = openBlock(block);
  if (next !== null) return goToBlock(next);
  if (!info()?.done) await finishPage(true);
  // Where every page is right, the book is only looked through.
  if (r.page!.id === page) return r.page!.blocks[block + 1] && goToBlock(block + 1);
  const first = openBlock();
  if (first !== null) await goToBlock(first);
});
