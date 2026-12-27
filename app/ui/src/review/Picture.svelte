<script lang="ts">
  // The page as it was scanned, with its words and blocks to click on.
  import RotateCw from "@lucide/svelte/icons/rotate-cw";
  import SquareDashed from "@lucide/svelte/icons/square-dashed";
  import ZoomIn from "@lucide/svelte/icons/zoom-in";
  import ZoomOut from "@lucide/svelte/icons/zoom-out";
  import { guard, w } from "../app.svelte.ts";
  import Switch from "../Switch.svelte";
  import { areaOf, changeBlock, readable, takeBox, turnPage } from "./edit.ts";
  import Menu from "./Menu.svelte";
  import { around, isPicture, type Box } from "./spots.ts";
  import { blockOf, goTo, linesOf, r, spots } from "./state.svelte.ts";

  let desk: HTMLElement;
  let sheet: HTMLElement;
  let width = $state(0);
  let drawn = $state<Box | null>(null);
  let pulled = $state<Box | null>(null);

  const page = $derived(r.page!);
  /** The same as long as the page is, however often its text changes. */
  const id = $derived(page.id);
  const now = $derived(blockOf());
  const percent = $derived(Math.round((100 * width) / page.width));

  const part = (value: number, whole: number) => `${(100 * value) / whole}%`;
  const place = (b: Box) =>
    `left:${part(b.x0, page.width)};top:${part(b.y0, page.height)};width:${part(b.x1 - b.x0, page.width)};height:${part(b.y1 - b.y0, page.height)}`;

  const zoom = (by: number) => (r.zoom = Math.min(4, Math.max(0.1, (width / page.width) * by)));

  // A new page is shown from its top.
  $effect(() => {
    void id;
    desk.scrollTo({ top: 0 });
  });

  // The picture follows the word chosen in the text, or else the line.
  $effect(() => {
    void [r.line, r.word, r.picture];
    (desk.querySelector(".word.now") ?? desk.querySelector(".at.now"))?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });

  /** Where the mouse is on the page, in its pixels. */
  function spot(e: PointerEvent): [number, number] {
    const { left, top, width, height } = sheet.getBoundingClientRect();
    const within = (at: number, size: number, whole: number) => Math.min(whole, Math.max(0, (at / size) * whole));
    return [within(e.clientX - left, width, page.width), within(e.clientY - top, height, page.height)];
  }
  const between = ([a, b]: [number, number], [c, d]: [number, number]): Box => ({ x0: Math.min(a, c), y0: Math.min(b, d), x1: Math.max(a, c), y1: Math.max(b, d) });

  /** Follows the mouse until it is let go. */
  function drag(e: PointerEvent, moved: (at: [number, number]) => void, done: () => void) {
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => moved(spot(m));
    el.addEventListener("pointermove", move);
    const end = () => {
      el.removeEventListener("pointermove", move);
      done();
    };
    el.addEventListener("lostpointercapture", end, { once: true });
  }

  function draw(e: PointerEvent) {
    if (!r.marking || e.button) return;
    const from = spot(e);
    drag(e, (to) => (drawn = between(from, to)), guard(async () => {
      const box = drawn;
      drawn = null;
      // A mere click marks nothing.
      if (!box || !r.marking || box.x1 - box.x0 < 8 || box.y1 - box.y0 < 8) return;
      await takeBox(box);
    }));
  }

  /** Pulls a corner of the chosen block. Corners are counted from the top left, row by row. */
  function pull(e: PointerEvent, corner: number) {
    const block = now!;
    const b = areaOf(block);
    const across: [number, number] = [corner % 2 ? b.x0 : b.x1, corner < 2 ? b.y1 : b.y0];
    drag(e, (to) => (pulled = between(across, to)), () => {
      const box = pulled;
      pulled = null;
      if (!box || box.x1 - box.x0 < 8 || box.y1 - box.y0 < 8) return;
      if (isPicture(linesOf(block)[0])) changeBlock({ area: box }, block);
      else r.area = { block, box };
    });
  }

  const boxOf = (block: number) => (block === now ? (pulled ?? (r.area?.block === block ? r.area.box : null)) : null) ?? around(linesOf(block));
  const name = (role: string) => w({ body: "kindBody", figure: "picture", verse: "kindVerse", page_number: "header", caption: "kindCaption" }[role] ?? role) ?? w("kindBody");
</script>

<section id="picture" aria-label={w("image")}>
  <div class="bar">
    <span class="with"><Switch on={r.blocks} label={w("showBlocks")} change={(on) => (r.blocks = on)} /><span>{w("blocks")}</span></span>
    <span class="gap"></span>
    <Menu label={w("mark")} hint={w("markMore")} disabled={!readable()} icon={SquareDashed}
      options={[["text", w("markText")], ["picture", w("markPicture")]]} pick={(kind) => (r.marking = kind as typeof r.marking)} />
    <button class="icon" aria-label={w("turn")} title={w("turn")} disabled={!readable()} onclick={turnPage}><RotateCw /></button>
    <button class="icon" aria-label={w("smaller")} title={w("smaller")} onclick={() => zoom(0.8)}><ZoomOut /></button>
    <button class="percent" title={w("fit")} aria-label={w("fit")} aria-pressed={r.zoom === null} onclick={() => (r.zoom = null)}>{percent}%</button>
    <button class="icon" aria-label={w("larger")} title={w("larger")} onclick={() => zoom(1.25)}><ZoomIn /></button>
  </div>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (so that the arrow keys move the picture) -->
  <div class="desk" tabindex="0" role="region" aria-label={w("image")} bind:this={desk}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class={["sheet", { marking: r.marking }]} bind:this={sheet} bind:clientWidth={width} onpointerdown={draw}
      style:width={r.zoom === null ? "100%" : `${r.zoom * page.width}px`} style:aspect-ratio="{page.width} / {page.height}">
      {#if r.picture}<img src={r.picture} alt="">{/if}
      <div class="marks" aria-hidden="true">
        {#each page.lines as line (line.id)}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (the text does the same) -->
          <div class={["at", { now: line.id === r.line }]} style={place(line.bbox)} onclick={() => goTo(line.id)}>
            {#each spots(line) as s, k}
              {const wide = $derived(Math.max(1, line.bbox.x1 - line.bbox.x0))}
              <i class={["word", { doubt: s.doubt, now: line.id === r.line && k === r.word }]}
                style:left="{(100 * (s.across[0] - line.bbox.x0)) / wide}%" style:width="{(100 * (s.across[1] - s.across[0])) / wide}%"
                onclick={(e) => { e.stopPropagation(); goTo(line.id, k); }}></i>
            {/each}
          </div>
        {/each}
        {#if r.blocks}
          {#each page.blocks as block, i}
            <div class={["frame", { chosen: i === now }]} style={place(boxOf(i))}>
              <button tabindex="-1" onclick={() => goTo(page.lines[block.start].id)} title={name(page.lines[block.start].role)}>{i + 1}</button>
              {#if i === now}
                {#each [0, 1, 2, 3] as corner}<u onpointerdown={(e) => pull(e, corner)}></u>{/each}
              {/if}
            </div>
          {/each}
        {/if}
        {#if drawn}<div class="drawn" style={place(drawn)}></div>{/if}
      </div>
    </div>
  </div>
</section>
