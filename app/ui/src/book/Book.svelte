<script lang="ts">
  // The whole book as one flowing text on paper: its contents, the text itself, and how it looks.
  import List from "@lucide/svelte/icons/list";
  import Paintbrush from "@lucide/svelte/icons/paintbrush";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import { Selection } from "prosemirror-state";
  import "prosemirror-view/style/prosemirror.css";
  import { onMount, tick, untrack } from "svelte";
  import { app, guard, toast, w } from "../app.svelte.ts";
  import { ask } from "../consent.js";
  import ContextMenu from "../ContextMenu.svelte";
  import type { Menu } from "../menu.ts";
  import Waiting from "../review/Waiting.svelte";
  import { r, show } from "../review/state.svelte.ts";
    import { countAgain, mount } from "./editor.ts";
  import { CM, PAPERS, rules } from "./look.ts";
  import NoteCard from "./NoteCard.svelte";
  import { digits } from "./numbers.ts";
  import { addressOf, describeAll } from "./pictures.ts";
  import { findPictures } from "./schema.ts";
  import { b, bookFont, editor, forgetText, loadFonts, loadText, saveText, startAgain } from "./state.svelte.ts";
  import Styles from "./Styles.svelte";
  import Toolbar from "./Toolbar.svelte";

  let place = $state<HTMLElement>();
  let desk = $state<HTMLElement>();
  let wideNow = $state(0);
  let room = $state(0);
  let contents = $state(false);

  const css = $derived(b.look && rules($state.snapshot(b.look), bookFont(), "#sheet"));
  const wide = $derived((PAPERS[b.look?.paper.size ?? "A4"] ?? PAPERS.A4)[0] * CM);
  // The paper is as wide as there is room, up to a third larger than it is.
  const scale = $derived(room ? Math.min(1.33, Math.max(0.4, room / wide)) : 1);
  const byPage = $derived(b.look?.paper.notes_by_page);
  const empty = $derived(!r.book?.pages.some((p) => p.engine));

  // WebKit, the window of Linux and the Mac, goes through all skipped paragraphs at every letter. That takes a third
  // of a second in a book of 600 pages, and Chromium on Windows does not do it.
  const skips = navigator.userAgent.includes("Chrome/");

  // All paragraphs are laid out anew when the paper gets another size, so that waits until the window has its size.
  $effect(() => {
    const now = wideNow;
    const timer = setTimeout(() => (room = now), untrack(() => room) ? 150 : 0);
    return () => clearTimeout(timer);
  });

  const toPage = guard(async (id: number) => {
    if (!r.book?.pages.some((p) => p.id === id)) return;
    await saveText();
    await show(id);
    app.screen = "review";
  });

  async function begin() {
    await loadText();
    await tick();
    editor.view?.destroy();
    editor.view = null;
    if (place && b.text) mount(place, b.text.flow, toPage);
    if (b.describing) describeAll();
    b.describing = false;
  }

  const again = guard(async () => {
    if (!(await ask(document.getElementById("again")))) return;
    await startAgain();
    await begin();
    toast(w("startedAgain"));
  });

  function goTo(pos: number) {
    const { view } = editor;
    if (!view) return;
    view.dispatch(view.state.tr.setSelection(Selection.near(view.state.doc.resolve(pos + 1))));
    (view.nodeDOM(pos) as HTMLElement | null)?.scrollIntoView({ block: "start" });
    contents = false;
    view.focus();
  }

  function closeMenu(menu: Menu, back: boolean) {
    if (b.menu === menu) b.menu = null;
    if (back) editor.view?.focus();
  }
  /** The text shows what is chosen in it by itself again. */
  function letGo() {
    const { view } = editor;
    if (view && !b.menu) view.dispatch(view.state.tr.setMeta("held", false));
  }

  findPictures(addressOf);

  onMount(() => {
    guard(begin)();
    loadFonts();
    return () => {
      guard(saveText)();
      editor.view?.destroy();
      editor.view = null;
      forgetText();
    };
  });

  $effect(() => {
    byPage;
    countAgain();
  });
</script>

<svelte:head>{@html `<style>${css ?? ""}</style>`}</svelte:head>

<main id="book" class="screen">
  <Waiting />
  {#if empty}
    <p class="none">{w("nothingRead")}</p>
  {/if}
  <div class="columns" hidden={empty}>
    <nav id="outline" class={{ open: contents }} aria-label={w("contents")}>
      <h2>{w("contents")}</h2>
      {#if b.heads.length}
        <ol>
          {#each b.heads as { pos, level, text, page }}
            <li style:--level={level}><button onclick={() => goTo(pos)}><bdi>{text}</bdi>{#if page}<span class="soft">{digits(page, text)}</span>{/if}</button></li>
          {/each}
        </ol>
      {:else}
        <p class="soft">{w("noHeadings")}</p>
      {/if}
    </nav>
    <section id="writing">
      <div class="bar tools" role="toolbar" aria-label={w("formatting")}>
        <button class="icon narrow" aria-label={w("contents")} title={w("contents")} aria-pressed={contents} onclick={() => (contents = !contents)}><List /></button>
        <Toolbar />
        <span class="gap"></span>
        {#if b.own}
          <button class="icon" aria-label={w("startAgain")} title={w("startAgain")} onclick={again}><RotateCcw /></button>
        {/if}
        <button class="icon narrow" aria-label={w("styles")} title={w("styles")} aria-pressed={b.open} onclick={() => (b.open = !b.open)}><Paintbrush /></button>
      </div>
      <div class="desk" bind:this={desk}>
        <div class="fit" bind:clientWidth={wideNow}>
          <div id="sheet" class={["paper", { skips }]} style:--s={scale} style:--page={JSON.stringify(w("pageShort"))} style:--none={JSON.stringify(w("saysNone"))} style:--done={JSON.stringify(w("saysDone"))} style:--decoration={JSON.stringify(w("decoration"))} bind:this={place} aria-label={app.open?.title}></div>
        </div>
      </div>
      <NoteCard />
    </section>
    <Styles />
  </div>
</main>

{#if b.menu}{#key b.menu}<ContextMenu menu={b.menu} closed={closeMenu} gone={letGo} />{/key}{/if}

<dialog id="again" aria-labelledby="again-title">
  <form method="dialog">
    <h2 id="again-title">{w("startAgain")}</h2>
    <p>{w("startAgainText")}</p>
    <div class="buttons">
      <button value="ok">{w("startAgainYes")}</button>
      <button value="" class="main">{w("cancel")}</button>
    </div>
  </form>
</dialog>
