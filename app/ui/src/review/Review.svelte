<script lang="ts">
  import CaseSensitive from "@lucide/svelte/icons/case-sensitive";
  import Check from "@lucide/svelte/icons/check";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import Columns2 from "@lucide/svelte/icons/columns-2";
  import Ellipsis from "@lucide/svelte/icons/ellipsis";
  import LayoutList from "@lucide/svelte/icons/layout-list";
  import PanelRight from "@lucide/svelte/icons/panel-right";
  import Replace from "@lucide/svelte/icons/replace";
  import Rows3 from "@lucide/svelte/icons/rows-3";
  import SpellCheck from "@lucide/svelte/icons/spell-check";
  import { onMount } from "svelte";
  import { app, readers, w, watch, type Reader } from "../app.svelte.ts";
  import { follow, tellAgain } from "./book.ts";
  import { doubtsLeft, lookOver, nextDoubt } from "./checks.ts";
  import Blocks from "./Blocks.svelte";
  import Compare from "./Compare.svelte";
  import { addTashkeel, readAgain, readable, setDone, lookAtCopied } from "./edit.ts";
  import Everywhere from "./Everywhere.svelte";
  import HadithPanel from "./HadithPanel.svelte";
  import CopiedPanel from "./CopiedPanel.svelte";
  import PoemPanel from "./PoemPanel.svelte";
  import { onKey } from "./keys.ts";
  import ContextMenu from "../ContextMenu.svelte";
  import { closeMenu, openMenu } from "./menus.ts";
  import Lines from "./Lines.svelte";
  import Menu from "./Menu.svelte";
  import Panel from "./Panel.svelte";
  import Picture from "./Picture.svelte";
  import ReplacePanel from "./Replace.svelte";
  import Single from "./Single.svelte";
  import { at, goTo, info, lineNow, r, showPicture, turnTo, type View } from "./state.svelte.ts";
  import { wordAt } from "./spots.ts";
  import { spots } from "./state.svelte.ts";
  import Strip from "./Strip.svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { closed, isChecked, nameOfMember, reviewsOf, t, view, wantsSecond } from "../team/team.svelte.ts";
  import Text from "./Text.svelte";
  import Waiting from "./Waiting.svelte";

  const VIEWS = $derived([["side", Columns2, w("viewSide")], ["blocks", LayoutList, w("viewBlocks")], ["lines", Rows3, w("viewLines")], ["words", CaseSensitive, w("viewWords")]] as const);
  const here = $derived(at());
  const pages = $derived(r.book?.pages ?? []);
  const checked = $derived(pages.filter(isChecked).length);
  const left = $derived(doubtsLeft());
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
  $effect(() => void showPicture().catch(() => {}));
  // The page the person looks at stays theirs, and others get the one before.
  const seen = $derived(app.screen === "review" ? r.page?.id ?? null : null);
  $effect(() => {
    if (t.team) invoke("look_at", { id: seen });
  });
  const names = $derived(reviewsOf(r.page?.id ?? -1).map(nameOfMember).join(w("comma")));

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
    ...(view() ? [["versions", w("pageHistory")] as const] : []),
  ]);
  function pick(what: string) {
    const [act, reader] = what.split(" ") as [string, Reader];
    if (act === "read") readAgain(reader);
    if (act === "compare") r.panel = { kind: "compare", reader };
    if (act === "versions") t.panel = "history";
    if (act === "tashkeel") addTashkeel("page");
  }
</script>

<svelte:document onselectionchange={follows} />
<svelte:window onkeydown={onKey} onfocus={lookAtCopied} />

<!-- It stays there while another screen is shown, so that the place in the book is kept. -->
<main id="review" class={["screen", { away: app.screen !== "review" }]} inert={app.screen !== "review"}>
  <Waiting />
  {#if r.book && r.page}
    <!-- svelte-ignore a11y_no_static_element_interactions (Shift F10 opens the menu too) -->
    <div id="desk" oncontextmenu={openMenu}>
      <Strip />
      <div id="work" class={{ open: r.open }}>
        <div class="bar tools">
          <div class="tabs" role="group" aria-label={w("view")}>
            {#each VIEWS as [view, Icon, name]}
              <button aria-pressed={r.view === view} title={name} onclick={() => look(view)}><Icon /><span>{name}</span></button>
            {/each}
          </div>
          <span class="gap"></span>
          <Menu label={w("pageTools")} icon={Ellipsis} disabled={!readable() && !view()} options={more} {pick} />
          <button class="short" title="{w('replace')} (Ctrl F)" aria-label={w("replace")} onclick={() => (r.panel = { kind: "replace" })}><Replace /><span>{w("replace")}</span></button>
          <button title="F8" disabled={!left} onmousedown={(e) => e.preventDefault()} onclick={() => nextDoubt()}><SpellCheck /><span>{w("nextDoubt")}</span></button>
          <button class="icon sider" aria-label={w("showPanel")} title={w("showPanel")} aria-pressed={r.open} onclick={() => (r.open = !r.open)}><PanelRight /></button>
        </div>
        <div id="middle">
          {#if r.view === "side"}<Picture /><Text />{:else if r.view === "blocks"}<Blocks />{:else if r.view === "lines"}<Lines />{:else}<Single />{/if}
          <Panel />
        </div>
        <footer id="foot">
          <div>
            <button class="icon" aria-label={w("previousPage")} title="{w('previousPage')} (Ctrl PgUp)" disabled={here <= 0} onclick={() => turnTo(-1)}>{#if rtl}<ChevronRight />{:else}<ChevronLeft />{/if}</button>
            <span>{w("place", here + 1, pages.length)}</span>
            <button class="icon" aria-label={w("nextPage")} title="{w('nextPage')} (Ctrl PgDn)" disabled={here >= pages.length - 1} onclick={() => turnTo(1)}>{#if rtl}<ChevronLeft />{:else}<ChevronRight />{/if}</button>
          </div>
          <span class="soft">{w("pagesChecked", checked, pages.length)}</span>
          {#if names}<span class="soft">{w("checkedBy", names)}</span>{/if}
          {#if info()?.done && !wantsSecond(r.page.id)}<button class="good" title={w("uncheck")} disabled={Boolean(closed())} onclick={() => setDone(false)}><CircleCheck />{w("checked")}</button>
          {:else}<button class="main" disabled={!info()?.engine || Boolean(closed())} title="Ctrl D" onclick={() => setDone(true)}><Check />{w(info()?.done ? "pageRightToo" : "pageRight")}</button>{/if}
        </footer>
      </div>
    </div>
  {/if}
</main>

{#if r.menu}{#key r.menu}<ContextMenu menu={r.menu} closed={closeMenu} />{/key}{/if}

{#if r.panel?.kind === "everywhere"}<Everywhere />
{:else if r.panel?.kind === "replace"}<ReplacePanel />
{:else if r.panel?.kind === "compare"}<Compare reader={r.panel.reader} />
{:else if r.panel?.kind === "hadith"}<HadithPanel hadith={r.panel.hadith} />
{:else if r.panel?.kind === "poem"}<PoemPanel verses={r.panel.verses} />
{:else if r.panel?.kind === "copied"}<CopiedPanel line={r.panel.line} copied={r.panel.copied} />{/if}
