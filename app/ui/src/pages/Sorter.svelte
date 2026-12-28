<script lang="ts">
  // All pages, small. They can be chosen, moved, turned and deleted.
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import ListChecks from "@lucide/svelte/icons/list-checks";
  import Plus from "@lucide/svelte/icons/plus";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import RotateCw from "@lucide/svelte/icons/rotate-cw";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { app, w } from "../app.svelte.ts";
  import { newBook } from "../files.ts";
  import { r, thumb } from "../review/state.svelte.ts";
  import FileQuestionMark from "@lucide/svelte/icons/file-question-mark";
  import { isGuest } from "../team/team.svelte.ts";
  import { moveBy, moveTo, pick, pickAll, pickOnSide, remove, theyAreRight, turn } from "./change.ts";
  import { onSide, pages, picked } from "./state.svelte.ts";

  const chosen = $derived(new Set(picked()));
  const all = $derived(pages());
  const lying = $derived(onSide());
  const rtl = $derived(app.settings.language === "ar");
  const first = $derived(chosen.has(all[0]?.id));
  const last = $derived(chosen.has(all.at(-1)?.id ?? -1));

  let list: HTMLElement;
  /** While pages are dragged: the one they would come before, or the end. */
  let before = $state<number | "end" | null>(null);

  function click(e: MouseEvent, id: number) {
    pick(id, e.shiftKey ? "upTo" : e.ctrlKey || e.metaKey ? "also" : "alone");
  }

  function spot(x: number, y: number): number | "end" | null {
    const over = document.elementFromPoint(x, y)?.closest<HTMLElement>("#thumbs li");
    if (!over) return before;
    const { left, width } = over.getBoundingClientRect();
    const id = Number(over.dataset.page);
    const after = x > left + width / 2 !== rtl;
    return after ? all[all.findIndex((page) => page.id === id) + 1]?.id ?? "end" : id;
  }

  // The system's own dragging does not work inside the window on Windows, so this follows the mouse itself. A finger
  // scrolls the list instead.
  function drag(e: PointerEvent, id: number) {
    if (isGuest() || e.button || e.pointerType === "touch" || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const from = [e.clientX, e.clientY];
    let now = from;
    let scroll: ReturnType<typeof setInterval> | undefined;
    const move = (m: PointerEvent) => {
      now = [m.clientX, m.clientY];
      if (before === null) {
        if (Math.hypot(now[0] - from[0], now[1] - from[1]) < 8) return;
        if (!chosen.has(id)) pick(id);
        scroll = setInterval(() => {
          const { top, bottom } = list.getBoundingClientRect();
          if (now[1] < top + 40) list.scrollBy(0, -14);
          if (now[1] > bottom - 40) list.scrollBy(0, 14);
        }, 16);
      }
      before = spot(now[0], now[1]) ?? id;
    };
    const stop = (put: boolean) => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("pointercancel", cancel);
      removeEventListener("keydown", key, true);
      clearInterval(scroll);
      if (before === null) return;
      const to = before;
      before = null;
      // The click that ends the dragging chooses nothing.
      const swallow = (c: Event) => c.stopPropagation();
      addEventListener("click", swallow, true);
      setTimeout(() => {
        removeEventListener("click", swallow, true);
        // The chosen pages cannot come before one of themselves, so they come before the next other one.
        const rest = to === "end" ? undefined : all.slice(all.findIndex((page) => page.id === to)).find((page) => !chosen.has(page.id));
        if (put) moveTo(rest?.id ?? null);
      });
    };
    const up = () => stop(true);
    const cancel = () => stop(false);
    const key = (k: KeyboardEvent) => {
      if (k.key !== "Escape") return;
      k.stopPropagation();
      stop(false);
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("pointercancel", cancel);
    addEventListener("keydown", key, true);
  }

  /** Keeps the page on the bench in sight, and the keyboard on it when it was in the list. */
  function follow(button: HTMLElement) {
    if (!button.ariaCurrent) return;
    button.scrollIntoView({ block: "nearest" });
    if (list?.contains(document.activeElement)) button.focus({ preventScroll: true });
  }
</script>

<section id="sorter" aria-label={w("pages")}>
  <div class="bar">
    <strong role="status">{w("pagesChosen", chosen.size)}</strong>
    <span class="gap"></span>
    {#if !isGuest()}<span class="mini">
      <button class="icon" aria-label={w("chooseAll")} title="{w('chooseAll')} (Ctrl A)" onclick={pickAll}><ListChecks /></button>
      <button class="icon" aria-label={w("moveEarlier")} title={w("moveEarlier")} disabled={first || r.busy} onclick={() => moveBy(-1)}>{#if rtl}<ChevronRight />{:else}<ChevronLeft />{/if}</button>
      <button class="icon" aria-label={w("moveLater")} title={w("moveLater")} disabled={last || r.busy} onclick={() => moveBy(1)}>{#if rtl}<ChevronLeft />{:else}<ChevronRight />{/if}</button>
      <button class="icon" aria-label={w("turnLeft")} title={w("turnLeft")} disabled={r.busy} onclick={() => turn(3)}><RotateCcw /></button>
      <button class="icon" aria-label={w("turnRight")} title={w("turnRight")} disabled={r.busy} onclick={() => turn(1)}><RotateCw /></button>
      <button class="icon" aria-label={w("deletePages")} title="{w('deletePages')} (Del)" disabled={r.busy || chosen.size === all.length} onclick={() => remove()}><Trash2 /></button>
    </span>
    <button onclick={newBook}><Plus /><span>{w("addPages")}</span></button>{/if}
  </div>
  {#if lying.length && !isGuest()}
    <div class="strip">
      <span role="status"><TriangleAlert /> {w("onSide", lying.length)}</span>
      <button onclick={() => pickOnSide()}>{w("chooseThem")}</button>
      <button onclick={() => theyAreRight()}>{w("theyAreRight")}</button>
    </div>
  {/if}
  <ol id="thumbs" bind:this={list} class={{ dragging: before !== null }}>
    {#each all as page, i (page.id)}
      <li data-page={page.id} class={{ before: before === page.id, after: before === "end" && i === all.length - 1 }}>
        <button aria-pressed={chosen.has(page.id)} aria-current={page.id === r.page?.id ? "page" : undefined} aria-label="{w('page', i + 1)}{lying.includes(page.id) ? w('comma') + w('lies') : ''}"
          onclick={(e) => click(e, page.id)} onpointerdown={(e) => drag(e, page.id)} {@attach follow}>
          {#if page.blank}<i class="blank" style:aspect-ratio="{page.width} / {page.height}"><FileQuestionMark /></i>{:else}<img src={thumb(page.id)} alt="" loading="lazy" decoding="async" draggable="false" style:aspect-ratio="{page.width} / {page.height}">{/if}
          <span>{i + 1}{#if lying.includes(page.id)}<TriangleAlert />{/if}</span>
        </button>
      </li>
    {/each}
  </ol>
  <p class="soft hint">{w(isGuest() ? "teamLeaderPages" : "sorterHow")}</p>
</section>
