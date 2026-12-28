<script lang="ts">
  // The text of the page beside its picture, block by block.
  import GripVertical from "@lucide/svelte/icons/grip-vertical";
  import { w } from "../app.svelte.ts";
  import BlockText from "./BlockText.svelte";
  import { changeBlock } from "./edit.ts";
  import PageNote from "./PageNote.svelte";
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
    <div class={["block", lines[0].role, { chosen: i === now, dragged: i === dragged, before: dragged !== null && before === i, after: dragged !== null && before === blocks.length && i === blocks.length - 1 }]}>
      <!-- svelte-ignore a11y_no_static_element_interactions (the buttons in the panel move it too) -->
      <span class="grip" title={w("dragBlock")} onpointerdown={(e) => drag(e, i)}><GripVertical /></span>
      <BlockText {start} {lines} />
    </div>
  {/each}
</section>
