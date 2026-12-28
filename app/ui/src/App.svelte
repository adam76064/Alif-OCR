<script lang="ts">
  import BookType from "@lucide/svelte/icons/book-type";
  import Check from "@lucide/svelte/icons/check";
  import FileDown from "@lucide/svelte/icons/file-down";
  import CircleQuestionMark from "@lucide/svelte/icons/circle-question-mark";
  import Languages from "@lucide/svelte/icons/languages";
  import LibraryIcon from "@lucide/svelte/icons/library";
  import Search from "@lucide/svelte/icons/search";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import SpellCheck from "@lucide/svelte/icons/spell-check";
  import Files from "@lucide/svelte/icons/files";
  import Redo2 from "@lucide/svelte/icons/redo-2";
  import Undo2 from "@lucide/svelte/icons/undo-2";
  import X from "@lucide/svelte/icons/x";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { onMount } from "svelte";
  import { doAgain, go, onKey, otherLanguage, takeBack } from "./actions.ts";
  import { app, guard, w, watch } from "./app.svelte.ts";
  import Book from "./book/Book.svelte";
  import { b } from "./book/state.svelte.ts";
  import Dialogs from "./Dialogs.svelte";
  import Export from "./export/Export.svelte";
  import { take, takeAsked } from "./files.ts";
  import Finder from "./Finder.svelte";
  import Help from "./Help.svelte";
  import Library from "./Library.svelte";
  import { follow, refresh } from "./library.ts";
  import NewBook from "./NewBook.svelte";
  import NoteStrip from "./NoteStrip.svelte";
  import Pages from "./pages/Pages.svelte";
  import { p } from "./pages/state.svelte.ts";
  import { openBook } from "./review/book.ts";
  import Review from "./review/Review.svelte";
  import { r } from "./review/state.svelte.ts";
  import Settings from "./Settings.svelte";
  import Tour from "./Tour.svelte";
  import Users from "@lucide/svelte/icons/users";
  import { asking, people, t } from "./team/team.svelte.ts";
  import TeamPanels from "./team/TeamPanels.svelte";
  import { lookDaily } from "./updates.ts";
  import { theme } from "./theme.svelte.ts";

  let dropping = $state(false);

  const screens = $derived([
    { id: "library", icon: LibraryIcon, name: w("library"), keys: "Ctrl 1" },
    { id: "pages", icon: Files, name: w("pages"), keys: "Ctrl 2" },
    { id: "review", icon: SpellCheck, name: w("review"), keys: "Ctrl 3" },
    { id: "book", icon: BookType, name: w("book"), keys: "Ctrl 4" },
    { id: "export", icon: FileDown, name: w("export"), keys: "Ctrl 5" },
  ] as const);

  const inBook = $derived(app.screen !== "library" && app.screen !== "settings");
  const back = $derived(app.screen === "book" ? b.here?.undo : r.book?.undo[0] || p.draft);
  const on = $derived(app.screen === "book" ? b.here?.redo : r.book?.undo[1]);

  $effect(() => {
    const { language, accent, white_paper, size, font, text_size } = app.settings;
    const root = document.documentElement;
    root.lang = language!;
    root.dir = language === "ar" ? "rtl" : "ltr";
    root.dataset.theme = theme();
    root.dataset.accent = accent;
    root.dataset.paper = white_paper ? "white" : "theme";
    root.style.setProperty("--scale", String(size));
    root.style.setProperty("--book-font", `"${font}"`);
    root.style.setProperty("--book-size", `${text_size}rem`);
  });

  // Words were settled in the review since the library was shown.
  $effect(() => {
    if (app.screen === "library") watch(refresh)();
  });

  onMount(() => {
    watch(follow)().then(() => {
      if (app.settings.start === "last" && !app.open && app.library?.last) openBook(app.library.last);
    });
    lookDaily();
    listen("asked", takeAsked).then(takeAsked);
    getCurrentWebview().onDragDropEvent(({ payload }) => {
      dropping = payload.type === "enter" || payload.type === "over";
      if (payload.type === "drop" && !document.querySelector("dialog[open]")) guard(take)(payload.paths);
    });
  });
</script>

<svelte:window onkeydown={onKey} />

<div id="frame">
  <nav id="rail" aria-label={w("workspaces")}>
    <div class="logo" aria-hidden="true">ا</div>
    {#each screens as { id, icon: Icon, name, keys }}
      {const off = $derived(id !== "library" && !app.open)}
      <button aria-current={app.screen === id ? "page" : undefined} data-to={id} disabled={off} title={off ? w("noBookOpen") : `${name} (${keys})`} onclick={() => go(id)}>
        <Icon /><span>{name}</span>
      </button>
    {/each}
    <span class="gap"></span>
    <button aria-current={app.screen === "settings" ? "page" : undefined} data-to="settings" title="{w('settings')} (Ctrl ,)" onclick={() => go("settings")}>
      <SettingsIcon /><span>{w("settings")}</span>
    </button>
  </nav>

  <header id="top">
    <h1><bdi>{inBook ? app.open?.title : w(app.screen)}</bdi></h1>
    <span class="gap"></span>
    <button id="finder" aria-label={w("findAction")} title="{w('findAction')} (Ctrl K)" onclick={() => (app.finder = true)}>
      <Search /><span>{w("findAction")}</span><kbd dir="ltr">Ctrl K</kbd>
    </button>
    {#if inBook}
      <button id="people" class={{ asked: asking().length }} title={w(t.team ? "team" : "shareTitle")} onclick={() => ((app.problem = null), (t.panel = "team"))}>
        <Users /><span>{t.team ? w("teamOnline", people().filter((m) => m.online).length, people().length || 1) : w("share")}</span></button>
    {/if}
    {#if inBook && app.screen !== "export"}
      <button class="icon" aria-label={w("undo")} title="{w('undo')} (Ctrl Z)" disabled={!back} onclick={takeBack}><Undo2 /></button>
      <button class="icon" aria-label={w("redo")} title="{w('redo')} (Ctrl Y)" disabled={!on} onclick={doAgain}><Redo2 /></button>
      <button class="main" title="Ctrl S" onclick={() => go("export")}><FileDown /><span>{w("exportBook")}</span></button>
    {/if}
    <button id="help" class="icon" aria-label={w("helpTitle")} title="{w('helpTitle')} (F1)" onclick={() => (app.help = true)}><CircleQuestionMark /></button>
    <button id="language" lang={app.settings.language === "ar" ? "en" : "ar"} onclick={otherLanguage}><Languages /><span>{w("otherLanguage")}</span></button>
  </header>

  <div id="told">
    <NoteStrip note={app.task} close={() => (app.task = null)} />
    <div class="strip bad" role="alert" hidden={!app.problem}>
      <span dir="auto">{app.problem ?? ""}</span>
      <button class="icon" aria-label={w("close")} title={w("close")} onclick={() => (app.problem = null)}><X /></button>
    </div>
  </div>

  <div id="stage">
    <Review />
    {#if app.screen === "pages"}<Pages />{/if}
    {#if app.open}{#key app.open.path}
      {#if app.screen === "book"}<Book />{/if}
      {#if app.screen === "export"}<Export />{/if}
    {/key}{/if}
    {#if app.screen === "library"}<Library {dropping} />{/if}
    {#if app.screen === "settings"}<Settings />{/if}
  </div>
</div>

<div id="toast" role="status" hidden={!app.toast}>
  {#if app.toast}
    <Check /><span>{app.toast.text}</span>
    {#if app.toast.undo}<button onclick={app.toast.undo}>{app.toast.name ?? w("undo")}</button>{/if}
  {/if}
</div>

<Dialogs />
<TeamPanels />
{#if app.files}{#key app.files}<NewBook />{/key}{/if}
{#if app.finder}<Finder />{/if}
{#if app.help}<Help />{/if}
{#if app.tour}<Tour />{/if}
