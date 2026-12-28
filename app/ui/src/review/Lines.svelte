<script lang="ts">
  // Every line of the picture with its text under it.
  import { w } from "../app.svelte.ts";
  import Crop from "./Crop.svelte";
  import Finds from "./Finds.svelte";
  import LineRow from "./LineRow.svelte";
  import PageNote from "./PageNote.svelte";
  import { isPicture, type Box } from "./spots.ts";
  import { goTo, linesOf, r, spots } from "./state.svelte.ts";

  let side: HTMLElement;
  const page = $derived(r.page!);
  /** The same as long as the page is, however often its text changes. */
  const id = $derived(page.id);
  const wide = (b: Box) => b.x1 - b.x0;
  const widest = $derived(Math.max(1, ...page.lines.filter((l) => !isPicture(l)).map((l) => wide(l.bbox))));
  /** A little more than the line, as its marks can stand out. */
  const roomy = (b: Box): Box => {
    const more = 0.12 * (b.y1 - b.y0);
    return { x0: b.x0, x1: b.x1, y0: Math.max(0, b.y0 - more), y1: Math.min(page.height, b.y1 + more) };
  };

  $effect(() => {
    void id;
    side.scrollTo({ top: 0 });
  });
</script>

<section id="under" aria-label={w("text")} bind:this={side}>
  <PageNote />
  {#each page.blocks as { start }, i (page.lines[start].id)}
    {const lines = $derived(linesOf(i))}
    {#if !isPicture(lines[0])}
      <div class={["both", lines[0].role]} dir={/\p{Script=Arabic}/u.test(lines[0].text) ? "rtl" : "ltr"}>
        {#each lines as line, k (line.id)}
          <Crop box={roomy(line.bbox)} width={(100 * wide(line.bbox)) / widest} pick={(word) => goTo(line.id, word)}
            marks={spots(line).map((s, n) => ({ spot: `${line.id},${n}`, across: s.across, now: line.id === r.line && n === r.word }))} />
          <LineRow {line} n={start + k + 1} />
        {/each}
        <Finds {lines} />
      </div>
    {/if}
  {/each}
</section>
