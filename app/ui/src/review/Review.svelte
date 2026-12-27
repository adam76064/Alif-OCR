<script lang="ts">
  import CaseSensitive from "@lucide/svelte/icons/case-sensitive";
  import Check from "@lucide/svelte/icons/check";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import Columns2 from "@lucide/svelte/icons/columns-2";
  import Ellipsis from "@lucide/svelte/icons/ellipsis";
  import PanelRight from "@lucide/svelte/icons/panel-right";
  import Replace from "@lucide/svelte/icons/replace";
  import Rows3 from "@lucide/svelte/icons/rows-3";
  import SpellCheck from "@lucide/svelte/icons/spell-check";
  import { onMount } from "svelte";
  import { app, readers, w, watch, type Reader } from "../app.svelte.ts";
  import NoteStrip from "../NoteStrip.svelte";
  import { follow, resume, tellAgain, unread } from "./book.ts";
  import { doubtsLeft, lookOver, nextDoubt } from "./checks.ts";
  import Compare from "./Compare.svelte";
  import { addTashkeel, readAgain, readable, setDone } from "./edit.ts";
  import Everywhere from "./Everywhere.svelte";
  import HadithPanel from "./HadithPanel.svelte";
  import { onKey } from "./keys.ts";
  import Lines from "./Lines.svelte";
  import Menu from "./Menu.svelte";
  import Panel from "./Panel.svelte";
  import Picture from "./Picture.svelte";
  import ReplacePanel from "./Replace.svelte";
  import Single from "./Single.svelte";
  import { at, goTo, info, lineNow, r, turnTo, type View } from "./state.svelte.ts";
  import { wordAt } from "./spots.ts";
  import { spots } from "./state.svelte.ts";
  import Strip from "./Strip.svelte";
  import Text from "./Text.svelte";

  const VIEWS = $derived([["side", Columns2, w("viewSide")], ["lines", Rows3, w("viewLines")], ["words", CaseSensitive, w("viewWords")]] as const);
  const here = $derived(at());
  const pages = $derived(r.book?.pages ?? []);
  const checked = $derived(pages.filter((p) => p.done).length);
  const left = $derived(doubtsLeft());
  const waiting = $derived(r.book && !r.book.reading ? unread() : 0);
  const online = $derived(r.book?.online ?? []);
  // Words are what this page looks different in, so their turning is told like a key in both directions.
  const rtl = $derived(app.settings.language === "ar");

  onMount(() => void watch(follow)());
  $effect(() => {
    void app.settings.language;
    tellAgain();
  });
  $effect(() => {
    if (app.settings.hadiths && r.book) lookOver();
  });

  async function look(view: View) {
    r.start = 0;
    r.view = view;
    // The same word stays the one the work is about.
    if (view !== "words" && r.line !== null) await goTo(r.line, r.word);
  }

  /** The word the cursor is in is the one shown beside the text. */
  function follows() {
    const field = document.activeElement as HTMLTextAreaElement | null;
    const line = lineNow();
    if (!line || field?.dataset?.line !== String(line.id)) return;
    r.word = wordAt(spots(line), field.selectionStart, field.selectionEnd);
  }

  const more = $derived([
    ...readers().map(([reader, name]) => [`read ${reader}`, `${w("againPage")}: ${name}`] as const),
    ...readers().filter(([reader]) => reader !== "offline").map(([reader, name]) => [`compare ${reader}`, w("compareWith", name)] as const),
    ["tashkeel", w("tashkeelPage")] as const,
  ]);
  function pick(what: string) {
    const [act, reader] = what.split(" ") as [string, Reader];
    if (act === "read") readAgain(reader);
    if (act === "compare") r.panel = { kind: "compare", reader };
    if (act === "tashkeel") addTashkeel("page");
  }
</script>

<svelte:document onselectionchange={follows} />
<svelte:window onkeydown={onKey} />

<!-- It stays there while another screen is shown, so that the place in the book is kept. -->
<main id="review" class={["screen", { away: app.screen !== "review" }]} inert={app.screen !== "review"}>
  <NoteStrip note={app.note ?? (r.marking ? { text: w(r.marking === "text" ? "markTextHow" : "markHow") } : null)} close={() => { app.note = null; r.marking = null; }} />
  {#if waiting}
    <div class="strip">
      <span role="status">{w({ lens: "pausedLens", ai: "pausedAi" }[online[0] as string] ?? "paused", waiting)}</span>
      <button class="main" onclick={() => resume(false)}>{w({ lens: "goLens", ai: "goAi" }[online[0] as string] ?? "goOn")}</button>
      {#if online.length}<button onclick={() => resume(true)}>{w(online.includes("screen_ai") ? "goBuiltIn" : "goOffline")}</button>{/if}
    </div>
  {/if}
  {#if r.book && r.page}
    <div id="desk">
      <Strip />
      <div id="work" class={{ open: r.open }}>
        <div class="bar tools">
          <div class="tabs" role="group" aria-label={w("view")}>
            {#each VIEWS as [view, Icon, name]}
              <button aria-pressed={r.view === view} title={name} onclick={() => look(view)}><Icon /><span>{name}</span></button>
            {/each}
          </div>
          <span class="gap"></span>
          <Menu label={w("pageTools")} icon={Ellipsis} disabled={!readable()} options={more} {pick} />
          <button class="short" title="{w('replace')} (Ctrl F)" aria-label={w("replace")} onclick={() => (r.panel = { kind: "replace" })}><Replace /><span>{w("replace")}</span></button>
          <button title="F8" disabled={!left} onmousedown={(e) => e.preventDefault()} onclick={() => nextDoubt()}><SpellCheck /><span>{w("nextDoubt")}</span></button>
          <button class="icon sider" aria-label={w("showPanel")} title={w("showPanel")} aria-pressed={r.open} onclick={() => (r.open = !r.open)}><PanelRight /></button>
        </div>
        <div id="middle">
          {#if r.view === "side"}<Picture /><Text />{:else if r.view === "lines"}<Lines />{:else}<Single />{/if}
          <Panel />
        </div>
        <footer id="foot">
          <div>
            <button class="icon" aria-label={w("previousPage")} title="{w('previousPage')} (Ctrl PgUp)" disabled={here <= 0} onclick={() => turnTo(-1)}>{#if rtl}<ChevronRight />{:else}<ChevronLeft />{/if}</button>
            <span>{w("place", here + 1, pages.length)}</span>
            <button class="icon" aria-label={w("nextPage")} title="{w('nextPage')} (Ctrl PgDn)" disabled={here >= pages.length - 1} onclick={() => turnTo(1)}>{#if rtl}<ChevronLeft />{:else}<ChevronRight />{/if}</button>
          </div>
          <span class="soft">{w("pagesChecked", checked, pages.length)}</span>
          {#if info()?.done}<button class="good" title={w("uncheck")} onclick={() => setDone(false)}><CircleCheck />{w("checked")}</button>
          {:else}<button class="main" disabled={!info()?.engine} title="Ctrl D" onclick={() => setDone(true)}><Check />{w("pageRight")}</button>{/if}
        </footer>
      </div>
    </div>
  {/if}
</main>

{#if r.panel?.kind === "everywhere"}<Everywhere />
{:else if r.panel?.kind === "replace"}<ReplacePanel />
{:else if r.panel?.kind === "compare"}<Compare reader={r.panel.reader} />
{:else if r.panel?.kind === "hadith"}<HadithPanel hadith={r.panel.hadith} />{/if}
