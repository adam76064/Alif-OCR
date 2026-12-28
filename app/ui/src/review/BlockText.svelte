<script lang="ts">
  // What stands in a block, to be corrected: a picture, a table by its cells, or lines.
  import { w } from "../app.svelte.ts";
  import Finds from "./Finds.svelte";
  import LineRow from "./LineRow.svelte";
  import PictureBlock from "./PictureBlock.svelte";
  import { inTable, isPicture, type Line } from "./spots.ts";
  import { r } from "./state.svelte.ts";

  /** `start` is the place of its first line on the page. */
  let { start, lines }: { start: number; lines: Line[] } = $props();

  const page = $derived(r.page!);
  const first = $derived(lines[0]);

  /** The lines of a table by their cells. */
  function cells(lines: Line[]) {
    const all = new Map<string, { cell: NonNullable<Line["cell"]>; lines: Line[] }>();
    for (const line of lines) {
      const cell = line.cell!;
      const key = `${cell.row},${cell.col}`;
      if (!all.has(key)) all.set(key, { cell, lines: [] });
      all.get(key)!.lines.push(line);
    }
    return [...all.values()];
  }
</script>

{#if isPicture(first)}
  <PictureBlock line={first} />
{:else if inTable(first)}
  {const shape = $derived(page.tables[first.cell!.table])}
  <div class="grid" dir={shape.rtl ? "rtl" : "ltr"} style:grid-template-columns={shape.widths.map((part) => `minmax(6rem, ${part * shape.widths.length}fr)`).join(" ")}>
    {#each cells(lines) as { cell, lines: inside } (`${cell.row},${cell.col}`)}
      <div class="cell" style:grid-area="{cell.row + 1} / {cell.col + 1} / span {cell.rows} / span {cell.cols}">
        {#each inside as line (line.id)}<LineRow {line} n={page.lines.indexOf(line) + 1} />{/each}
      </div>
    {/each}
  </div>
{:else}
  <div class={{ pairs: first.role === "verse" }} dir={first.role === "verse" ? "rtl" : undefined}>
    {#each lines as line, k (line.id)}
      <!-- The halves of a verse stand side by side, as in the book. -->
      {const alone = $derived(line.role === "verse" && line.starts_paragraph && (lines[k + 1]?.starts_paragraph ?? true))}
      <div class={{ alone }}><LineRow {line} n={start + k + 1} /></div>
    {/each}
  </div>
  {#if ["header", "page_number"].includes(first.role)}<p class="find"><span>{w("leftOut")}</span></p>{/if}
{/if}
<Finds {lines} />
