<script lang="ts">
  // One block of the page at a time, large, with its text beside or under it.
  import Check from "@lucide/svelte/icons/check";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import { untrack } from "svelte";
  import { app, w } from "../app.svelte.ts";
  import { closed } from "../team/team.svelte.ts";
  import { isRight, openBlock, rightBlock, stepBlock } from "./blocks.ts";
  import BlockText from "./BlockText.svelte";
  import Crop from "./Crop.svelte";
  import { areaOf } from "./edit.ts";
  import { nameOf } from "./kinds.ts";
  import PageNote from "./PageNote.svelte";
  import { inTable, isPicture } from "./spots.ts";
  import { at, blockOf, goTo, info, linesOf, r, spots } from "./state.svelte.ts";

  const LETTERS = 2.6; // rem. A line of the scan is about as tall as a line of the text

  let side: HTMLElement;
  let [width, height] = $state([0, 0]);
  /** The block that was shown last, for when its lines are gone. */
  let last = { page: -1, block: 0 };

  const page = $derived(r.page!);
  const rtl = $derived(app.settings.language === "ar");
  const block = $derived(blockOf());
  const lines = $derived(block === null ? [] : linesOf(block));
  const right = $derived(page.blocks.map((_, k) => isRight(k)));
  const others = $derived(block !== null && right.some((done, k) => !done && k !== block));
  const box = $derived(block === null ? null : areaOf(block));
  const picture = $derived(Boolean(lines[0] && isPicture(lines[0])));
  const wide = $derived(box ? box.x1 - box.x0 : 1);
  /** How wide the scan of the block is drawn at most, in rem. Pictures are not made larger than they are. */
  const most = $derived.by(() => {
    if (picture) return wide / 16;
    const tall = lines.map((l) => l.bbox.y1 - l.bbox.y0).sort((a, b) => a - b);
    return (LETTERS * wide) / Math.max(1, tall[tall.length >> 1] ?? 1);
  });
  /** A long block stands beside its scan, as one of them would push the other out of sight. */
  const beside = $derived.by(() => {
    if (!box || width < (inTable(lines[0]) ? 1000 : 640)) return false;
    return (Math.min(width, most * 16) * (box.y1 - box.y0)) / wide > 0.38 * height;
  });
  const marks = $derived(picture ? [] : lines.flatMap((l) => spots(l).map((s, k) => ({
    line: l.id, k, spot: `${l.id},${k}`, across: s.across, down: [l.bbox.y0, l.bbox.y1] as [number, number], doubt: s.doubt, now: l.id === r.line && k === r.word,
  }))));

  // A new page begins with the first block that is still to be checked.
  $effect(() => {
    if (block !== null) return void (last = { page: page.id, block });
    const { length } = page.blocks;
    if (length) untrack(() => (r.line = linesOf(last.page === page.id ? Math.min(last.block, length - 1) : openBlock() ?? 0)[0].id));
  });
  const shown = $derived(`${page.id},${block}`);
  $effect(() => {
    void shown;
    side.scrollTo({ top: 0 });
  });

  const how = (k: number) => w(right[k] ? "checked" : "blockOpen");
  const doubtful = (k: number) => linesOf(k).some((l) => spots(l).some((s) => s.doubt));
  function follow(button: HTMLElement) {
    if (button.ariaCurrent) button.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
</script>

<section id="blocks" aria-label={w("viewBlocks")}>
  {#if page.blocks.length}
    <div class="bar">
      <ol aria-label={w("blocks")}>
        {#each page.blocks as { start }, k (page.lines[start].id)}
          {const name = $derived(w("blockIs", k + 1, nameOf(page.lines[start].role), how(k)))}
          <li><button aria-current={k === block ? "true" : undefined} aria-label={name} title={name} class={{ right: right[k], doubtful: !right[k] && doubtful(k) }}
            onclick={() => goTo(page.lines[start].id)} {@attach follow}>{k + 1}{#if right[k]}<Check />{/if}</button></li>
        {/each}
      </ol>
      <span class="soft" role="status">{w("blocksChecked", right.filter(Boolean).length, right.length)}</span>
    </div>
  {/if}
  <div class="one" bind:this={side} bind:clientWidth={width} bind:clientHeight={height}>
    <PageNote />
    {#if block !== null && box}
      <div class={["pair", { beside }]}>
        <div class="scan" style:max-width="{most}rem">
          <!-- A picture stands below with its buttons, so it is not shown twice. -->
          {#if !picture}<Crop {box} {marks} pick={(i) => goTo(marks[i].line, marks[i].k)} />{/if}
        </div>
        <div class={["block", lines[0].role]}><BlockText start={page.blocks[block].start} {lines} /></div>
      </div>
    {/if}
  </div>
  {#if block !== null}
    <div class="bar go">
      <button title="Alt PgUp" aria-label={w("previousBlock")} disabled={block === 0 && at() === 0} onclick={() => stepBlock(-1)}>{#if rtl}<ChevronRight />{:else}<ChevronLeft />{/if}<span>{w("previousBlock")}</span></button>
      <button class="main" title="Ctrl Enter" disabled={Boolean(closed() || (info()?.done && block === page.blocks.length - 1))} onclick={() => rightBlock()}>
        <Check />{w(right[block] ? (others ? "blockNext" : info()?.done ? "nextBlock" : "pageRight") : others ? "blockRight" : "blockLast")}
      </button>
      <button title="Alt PgDn" aria-label={w("nextBlock")} disabled={block === page.blocks.length - 1 && at() === r.book!.pages.length - 1} onclick={() => stepBlock(1)}><span>{w("nextBlock")}</span>{#if rtl}<ChevronLeft />{:else}<ChevronRight />{/if}</button>
    </div>
  {/if}
</section>
