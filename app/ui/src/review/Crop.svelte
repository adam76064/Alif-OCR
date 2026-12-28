<script lang="ts">
  // A part of the page's picture, with a word marked in it.
  import type { Box } from "./spots.ts";
  import { r } from "./state.svelte.ts";

  /** A word: where it is across, and down where the part has more than one line. `spot` is its line and its number there. */
  type Mark = { across: [number, number]; down?: [number, number]; now?: boolean; doubt?: boolean; spot?: string };

  let { box, marks = [], width = 100, pick }: { box: Box; marks?: Mark[]; width?: number; pick?: (nth: number) => void } = $props();

  const page = $derived(r.page!);
  const wide = $derived(Math.max(1, box.x1 - box.x0));
  const tall = $derived(Math.max(1, box.y1 - box.y0));
  /** Where a part of this size stands in the whole, as backgrounds want it. */
  const place = (from: number, size: number, whole: number) => (whole > size ? (100 * from) / (whole - size) : 0);
</script>

<div class="crop" style:width="{width}%" style:aspect-ratio="{wide} / {tall}"
  style:background-image={r.picture ? `url("${r.picture}")` : null}
  style:background-size="{(100 * page.width) / wide}% {(100 * page.height) / tall}%"
  style:background-position="{place(box.x0, wide, page.width)}% {place(box.y0, tall, page.height)}%">
  {#each marks as { across, down, now, doubt, spot }, i}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (the text below does the same) -->
    <i class={{ now, doubt }} data-spot={spot} style:top={down && `${(100 * (down[0] - box.y0)) / tall}%`} style:height={down && `${(100 * (down[1] - down[0])) / tall}%`}
      style:left="{(100 * (across[0] - box.x0)) / wide}%" style:width="{(100 * (across[1] - across[0])) / wide}%" onclick={() => pick?.(i)}></i>
  {/each}
</div>
