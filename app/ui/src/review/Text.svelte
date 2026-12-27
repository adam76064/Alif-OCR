<script lang="ts">
  // The text of the page beside its picture, block by block.
  import GripVertical from "@lucide/svelte/icons/grip-vertical";
  import { w } from "../app.svelte.ts";
  import { changeBlock } from "./edit.ts";
  import Finds from "./Finds.svelte";
  import LineRow from "./LineRow.svelte";
  import PageNote from "./PageNote.svelte";
  import PictureBlock from "./PictureBlock.svelte";
  import { inTable, isPicture, type Line } from "./spots.ts";
  import { blockOf, r } from "./state.svelte.ts";

  let side: HTMLElement;
  /** The block being dragged, and the one it would come before. */
  let dragged = $state<number | null>(null);
  let before = $state(0);

  const page = $derived(r.page!);
  /** The same as long as the page is, however often its text changes. */
  const id = $derived(page.id);
  const now = $derived(blockOf());
  const blocks = $derived(page.blocks.map(({ start, end }) => ({ start, lines: page.lines.slice(start, end) })));

  $effect(() => {
    void id;
    side.scrollTo({ top: 0 });
  });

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

  // The system's own dragging does not work inside the window on Windows, so this follows the mouse itself.
  function drag(e: PointerEvent, block: number) {
    if (e.button) return;
    e.preventDefault();
    const grip = e.currentTarget as HTMLElement;
    grip.setPointerCapture(e.pointerId);
    dragged = before = block;
    const move = (m: PointerEvent) => {
      const middles = [...side.querySelectorAll(".block")].map((b) => b.getBoundingClientRect()).map((b) => (b.top + b.bottom) / 2);
      before = middles.filter((middle) => middle < m.clientY).length;
      const { top, bottom } = side.getBoundingClientRect();
      if (m.clientY < top + 40) side.scrollBy(0, -12);
      if (m.clientY > bottom - 40) side.scrollBy(0, 12);
    };
    const end = () => {
      grip.removeEventListener("pointermove", move);
      if (dragged !== null && before !== dragged && before !== dragged + 1) changeBlock({ move: before }, dragged);
      dragged = null;
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("lostpointercapture", end, { once: true });
  }
</script>

<section id="text" aria-label={w("text")} bind:this={side}>
  <PageNote />
  {#each blocks as { start, lines }, i (lines[0].id)}
    {const first = $derived(lines[0])}
    <div class={["block", first.role, { chosen: i === now, dragged: i === dragged, before: dragged !== null && before === i, after: dragged !== null && before === blocks.length && i === blocks.length - 1 }]}>
      <!-- svelte-ignore a11y_no_static_element_interactions (the buttons in the panel move it too) -->
      <span class="grip" title={w("dragBlock")} onpointerdown={(e) => drag(e, i)}><GripVertical /></span>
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
    </div>
  {/each}
</section>
