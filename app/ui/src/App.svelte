<script lang="ts">
  import Check from "@lucide/svelte/icons/check";
  import FileDown from "@lucide/svelte/icons/file-down";
  import Languages from "@lucide/svelte/icons/languages";
  import LibraryIcon from "@lucide/svelte/icons/library";
  import Search from "@lucide/svelte/icons/search";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import SpellCheck from "@lucide/svelte/icons/spell-check";
  import Redo2 from "@lucide/svelte/icons/redo-2";
  import Undo2 from "@lucide/svelte/icons/undo-2";
  import X from "@lucide/svelte/icons/x";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { onMount } from "svelte";
  import { go, onKey, otherLanguage } from "./actions.ts";
  import { app, guard, w, watch } from "./app.svelte.ts";
  import Dialogs from "./Dialogs.svelte";
  import { take } from "./files.ts";
  import Finder from "./Finder.svelte";
  import Library from "./Library.svelte";
  import { follow, refresh } from "./library.ts";
  import NewBook from "./NewBook.svelte";
  import NoteStrip from "./NoteStrip.svelte";
  import { openBook } from "./review/book.ts";
  import { redo, undo } from "./review/edit.ts";
  import Review from "./review/Review.svelte";
  import { save } from "./review/save.ts";
  import { r } from "./review/state.svelte.ts";
  import Settings from "./Settings.svelte";

  let dropping = $state(false);

  const screens = $derived([
    { id: "library", icon: LibraryIcon, name: w("library"), keys: "Ctrl 1" },
    { id: "review", icon: SpellCheck, name: w("review"), keys: "Ctrl 2" },
  ] as const);

  $effect(() => {
    const { language, colours, size, font, text_size } = app.settings;
    const root = document.documentElement;
    root.lang = language!;
    root.dir = language === "ar" ? "rtl" : "ltr";
    root.dataset.colours = colours;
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
      {const off = $derived(id === "review" && !app.open)}
      <button aria-current={app.screen === id ? "page" : undefined} disabled={off} title={off ? w("noBookOpen") : `${name} (${keys})`} onclick={() => go(id)}>
        <Icon /><span>{name}</span>
      </button>
    {/each}
    <span class="gap"></span>
    <button aria-current={app.screen === "settings" ? "page" : undefined} title="{w('settings')} (Ctrl ,)" onclick={() => go("settings")}>
      <SettingsIcon /><span>{w("settings")}</span>
    </button>
  </nav>

  <header id="top">
    <h1><bdi>{app.screen === "review" ? app.open?.title : w(app.screen)}</bdi></h1>
    <span class="gap"></span>
    <button id="finder" aria-label={w("findAction")} title="{w('findAction')} (Ctrl K)" onclick={() => (app.finder = true)}>
      <Search /><span>{w("findAction")}</span><kbd dir="ltr">Ctrl K</kbd>
    </button>
    {#if app.screen === "review"}
      <button class="icon" aria-label={w("undo")} title="{w('undo')} (Ctrl Z)" disabled={!r.book?.undo[0]} onclick={() => undo()}><Undo2 /></button>
      <button class="icon" aria-label={w("redo")} title="{w('redo')} (Ctrl Y)" disabled={!r.book?.undo[1]} onclick={() => redo()}><Redo2 /></button>
      <button class="main" title="Ctrl S" onclick={save}><FileDown /><span>{w("saveBook")}</span></button>
    {/if}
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
    {#if app.screen === "library"}<Library {dropping} />{/if}
    {#if app.screen === "settings"}<Settings />{/if}
  </div>
</div>

<div id="toast" role="status" hidden={!app.toast}>
  {#if app.toast}
    <Check /><span>{app.toast.text}</span>
    {#if app.toast.undo}<button onclick={app.toast.undo}>{w("undo")}</button>{/if}
  {/if}
</div>

<Dialogs />
{#if app.files}{#key app.files}<NewBook />{/key}{/if}
{#if app.finder}<Finder />{/if}
