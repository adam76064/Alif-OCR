<script lang="ts">
  import Search from "@lucide/svelte/icons/search";
  import { getVersion } from "@tauri-apps/api/app";
  import { invoke } from "@tauri-apps/api/core";
  import * as dialog from "@tauri-apps/plugin-dialog";
  import notice from "../../../NOTICE?raw";
  import { app, change, guard, toast, readers, w, watch, type Settings } from "./app.svelte.ts";
  import Dictionary from "./Dictionary.svelte";
  import Poetry from "./Poetry.svelte";
  import { setHadiths, setUpAi } from "./consent.js";
  import Dialog from "./Dialog.svelte";
  import { kindsOfFile } from "./files.ts";
  import { lookForUpdate } from "./updates.ts";
  import { refresh, show } from "./library.ts";
  import { ACCENTS, FONTS, THEMES, GROUPS, KEYS, type Group, type Option } from "./options.ts";
  import Switch from "./Switch.svelte";

  type Storage = { folder: string; books: [number, number]; deleted: [number, number]; hadiths: number; describers: number };

  let search = $state("");
  let storage = $state<Storage | null>(null);
  let version = $state("");
  let emptying = $state(false);
  let showNotice = $state(false);
  let spent = $state("0");
  let looking = $state(false);

  getVersion().then((v) => (version = v));
  watch(async () => {
    spent = (await invoke<number>("ai_spent")).toFixed(2);
  })();
  const look = guard(async () => {
    looking = true;
    try {
      if (!(await lookForUpdate())) toast(w("updateNone"));
    } finally {
      looking = false;
    }
  });
  const measure = watch(async () => {
    storage = await invoke<Storage>("storage");
  });
  $effect(() => {
    void app.library;
    measure();
  });

  const groups = $derived.by((): Group[] => {
    const text = search.trim().toLowerCase();
    if (!text) return GROUPS.filter((g) => g.id === app.group);
    const has = (...keys: (string | undefined)[]) => keys.some((k) => k && w(k).toLowerCase().includes(text));
    return GROUPS.map((g) => ({ ...g, options: has(g.name) ? g.options : g.options.filter((o) => has(o.name, o.note)) }))
      .filter((g) => g.options.length || has(g.name));
  });

  const valueOf = (o: Option) => (o.step ? app.settings.steps[o.step] : o.file ? app.settings.export[o.file] : app.settings[o.key!]);
  const set = guard((o: Option, value: unknown) => {
    if (o.key === "hadiths") return setHadiths(value as boolean);
    if (o.step) return change({ steps: { ...app.settings.steps, [o.step]: value as boolean } });
    if (o.file) return change({ export: { ...app.settings.export, [o.file]: value } });
    const part: Partial<Settings> = { [o.key!]: value };
    // The usual reader cannot be one that is turned off.
    if ((o.key === "lens" || o.key === "ai") && !value && app.settings.reader === o.key) part.reader = "offline";
    return change(part);
  });

  const defaults = guard(async (group: Group) => {
    const usual = await invoke<Settings>("usual_settings");
    const part: Record<string, unknown> = {};
    for (const { key, step } of group.options) {
      if (step) part.steps = { ...(part.steps ?? $state.snapshot(app.settings.steps)) as object, [step]: usual.steps[step] };
      else if (key && key !== "language") part[key] = usual[key];
    }
    if (group.id === "general") part.folder = null;
    if (group.id === "saving") part.export = usual.export;
    if (group.id === "online" && ["lens", "ai"].includes(app.settings.reader)) part.reader = "offline";
    await change(part);
    if ("folder" in part) await refresh();
  });

  const chooseFolder = guard(async () => {
    const folder = await dialog.open({ directory: true, defaultPath: storage?.folder });
    if (!folder) return;
    await change({ folder });
    await refresh();
  });

  const empty = guard(async () => {
    emptying = false;
    await invoke("empty_deleted");
    await measure();
  });
  const deleteHadiths = guard(async () => {
    await change({ hadiths: false });
    await invoke("delete_hadiths");
    await measure();
  });
  const deleteDescribers = guard(async () => {
    await invoke("delete_describers");
    await measure();
  });
  const size = (bytes: number) => w("megabytes", (bytes / 1e6).toLocaleString("en", { maximumFractionDigits: bytes < 1e7 ? 1 : 0 }));

</script>

{#snippet line(name: string, note: string | undefined, control: import("svelte").Snippet)}
  <div class="row">
    <div><strong>{name}</strong>{#if note}<span class="soft"><bdi>{note}</bdi></span>{/if}</div>
    {@render control()}
  </div>
{/snippet}

{#snippet control(o: Option)}
  {#if o.special === "folder"}
    <button onclick={chooseFolder}>{w("change")}</button>
  {:else if o.special === "ai"}
    <button onclick={guard(async () => void (await setUpAi()))}>{w("setUp")}</button>
  {:else if o.special === "themes"}
    <div class="themes" role="radiogroup" aria-label={w(o.name)}>
      {#each THEMES as [value, name]}
        <button role="radio" aria-checked={app.settings.colours === value} onclick={() => set(o, value)}>
          <span aria-hidden="true">
            {#each value === "system" ? ["light", "dark"] : [value] as look}<i class="small-window" data-look={look}><b></b><u>{w("sampleLetters")}</u><s></s><s></s></i>{/each}
          </span>
          {w(name)}
        </button>
      {/each}
    </div>
  {:else if o.special === "accents"}
    {const own = $derived(app.settings.colours.startsWith("contrast"))}
    <div class="accents" role="radiogroup" aria-label={w(o.name)}>
      {#each ACCENTS as [value, name]}
        <button role="radio" disabled={own} aria-checked={!own && app.settings.accent === value} onclick={() => set(o, value)}><i data-accent={value}></i>{w(name)}</button>
      {/each}
    </div>
  {:else if o.special === "text"}
    <input dir="auto" autocomplete="off" aria-label={w(o.name)} value={app.settings[o.key!]} onchange={(e) => set(o, e.currentTarget.value.trim())}>
  {:else if o.special}
    <select aria-label={w(o.name)} value={app.settings[o.key!]} onchange={(e) => set(o, e.currentTarget.value)}>
      {#if o.special === "font"}
        {#each FONTS as font}<option value={font}>{font}</option>{/each}
      {:else if o.special === "file"}
        {#each kindsOfFile() as [ending, name]}<option value={ending}>{name}</option>{/each}
      {:else}
        {#each readers() as [id, name]}<option value={id}>{name}</option>{/each}
      {/if}
    </select>
  {:else if o.choices}
    <div class="tabs" role="group" aria-label={w(o.name)}>
      {#each o.choices as [value, name]}
        <button aria-pressed={valueOf(o) === value} onclick={() => set(o, value)}>{name.startsWith("$") ? name : w(name)}</button>
      {/each}
    </div>
  {:else}
    <Switch on={Boolean(valueOf(o))} label={w(o.name)} change={(on) => set(o, on)} />
  {/if}
{/snippet}

<main id="settings" class="screen">
  <nav id="groups" aria-label={w("settings")}>
    <label class="search"><Search /><input bind:value={search} placeholder={w("searchSettings")} aria-label={w("searchSettings")} /></label>
    <ul>
      {#each GROUPS as { id, name, icon: Icon }}
        <li><button aria-current={!search && app.group === id ? "true" : undefined} onclick={() => ([app.group, search] = [id, ""])}><Icon /><span>{w(name)}</span></button></li>
      {/each}
    </ul>
  </nav>
  <div id="options">
    {#each groups as group (group.id)}
      <section>
        <h2><group.icon />{w(group.name)}</h2>
        {#if group.note}<p class="soft">{w(group.note)}</p>{/if}
        {#each group.options as o (o.name)}
          {#snippet mine()}{@render control(o)}{/snippet}
          {@render line(w(o.name), o.special === "folder" ? storage?.folder : o.key === "ai_limit" ? w("setLimitMore", spent) : o.note && w(o.note), mine)}
        {/each}
        {#if group.id === "look"}
          <p class="sample" lang="ar" dir="rtl">الكِتَابُ خَيْرُ جَلِيسٍ في الزَّمَان، ومن وجد كتابًا فقد وجد صديقًا.</p>
        {:else if group.id === "help"}
          <Poetry />
          <Dictionary />
        {:else if group.id === "keys"}
          <dl class="keys">
            {#each KEYS as [keys, name]}<div><dt>{w(name)}</dt><dd><kbd dir="ltr">{keys}</kbd></dd></div>{/each}
          </dl>
        {:else if group.id === "storage" && storage}
          {const { books, deleted, hadiths, describers } = $derived(storage)}
          {#snippet openButton()}<button onclick={() => show(null)}>{w("openFolder")}</button>{/snippet}
          {#snippet emptyButton()}<button disabled={!deleted[0]} onclick={() => (emptying = true)}>{w("empty")}</button>{/snippet}
          {#snippet hadithButton()}<button disabled={!hadiths} onclick={deleteHadiths}>{w("remove")}</button>{/snippet}
          {#snippet describerButton()}<button disabled={!describers} onclick={deleteDescribers}>{w("remove")}</button>{/snippet}
          {@render line(w("storageBooks"), w("storageSize", books[0], size(books[1])), openButton)}
          {@render line(w("storageDeleted"), deleted[0] ? w("storageSize", deleted[0], size(deleted[1])) : w("storageNone"), emptyButton)}
          {@render line(w("storageHadiths"), hadiths ? size(hadiths) : w("storageNone"), hadithButton)}
          {@render line(w("storageDescribers"), describers ? size(describers) : w("storageNone"), describerButton)}
        {:else if group.id === "about"}
          {#snippet noticeButton()}<button onclick={() => (showNotice = true)}>{w("show")}</button>{/snippet}
          {#snippet updateButton()}<button disabled={looking} onclick={look}>{w(looking ? "lookingNow" : "lookNow")}</button>{/snippet}
          {@render line("Alif-OCR", w("version", version), updateButton)}
          {@render line(w("builtOn"), undefined, noticeButton)}
        {/if}
        {#if group.options.length && !search}
          <button class="link" onclick={() => defaults(group).then(() => toast(w("defaultsDone")))}>{w("defaults")}</button>
        {/if}
      </section>
    {:else}
      <p class="none">{w("noSetting")}</p>
    {/each}
  </div>
</main>

{#if emptying}
  <Dialog title={w("emptyTitle")} close={() => (emptying = false)}>
    <p>{w("storageSize", storage?.deleted[0], size(storage?.deleted[1] ?? 0))}. {w("emptyText")}</p>
    <footer>
      <button data-first onclick={() => (emptying = false)}>{w("cancel")}</button>
      <button class="bad" onclick={empty}>{w("emptyYes")}</button>
    </footer>
  </Dialog>
{/if}
{#if showNotice}
  <Dialog title={w("builtOn")} close={() => (showNotice = false)} wide><pre class="notice" dir="ltr" lang="en">{notice}</pre></Dialog>
{/if}
