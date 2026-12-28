<script lang="ts">
  // The files a book is saved as: which ones, how they are made, and what they will look like.
  import BookOpen from "@lucide/svelte/icons/book-open";
  import Braces from "@lucide/svelte/icons/braces";
  import Check from "@lucide/svelte/icons/check";
  import FileDown from "@lucide/svelte/icons/file-down";
  import FileText from "@lucide/svelte/icons/file-text";
  import ScanEye from "@lucide/svelte/icons/scan-eye";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import Image from "@lucide/svelte/icons/image";
  import ScanText from "@lucide/svelte/icons/scan-text";
  import SpellCheck from "@lucide/svelte/icons/spell-check";
  import Type from "@lucide/svelte/icons/type";
  import { invoke } from "@tauri-apps/api/core";
  import * as dialog from "@tauri-apps/plugin-dialog";
  import { onMount } from "svelte";
  import { go } from "../actions.ts";
  import { app, guard, nameOf, w } from "../app.svelte.ts";
  import { b, forgetText, loadFonts, loadText, type Details, type Options } from "../book/state.svelte.ts";
  import { ask } from "../consent.js";
  import { pickTarget } from "../files.ts";
  import { show as showInFolder } from "../library.ts";
  import { readPages } from "../ranges.ts";
  import { renamed, unread } from "../review/book.ts";
  import { r } from "../review/state.svelte.ts";
  import Waiting from "../review/Waiting.svelte";
  import Switch from "../Switch.svelte";
  import Preview from "./Preview.svelte";

  const KINDS = [
    ["docx", FileText, "word", "wordMore"], ["pdf", ScanText, "searchable", "searchableMore"], ["epub", BookOpen, "ebook", "ebookMore"],
    ["txt", Type, "plain", "plainMore"], ["json", Braces, "data", "dataMore"], ["images", Image, "pagePictures", "pagePicturesMore"],
  ] as const;
  const FIELDS = ["author", "editor", "publisher", "year", "volume"] as const;

  let kinds = $state<string[]>([app.settings.file]);
  let shown = $state(app.settings.file);
  let options = $state<Options | null>(null);
  let details = $state<Details | null>(null);
  let title = $state("");
  let range = $state("");
  let busy = $state(false);
  /** What was saved last. */
  let saved = $state.raw<string[]>([]);
  let replace = $state.raw<string[]>([]);

  const doubts = $derived(r.book?.pages.reduce((sum, p) => sum + p.doubts, 0) ?? 0);
  const missing = $derived(r.book ? unread() + r.book.pages.filter((p) => p.error).length : 0);
  /** Pictures that blind readers are told nothing of. */
  const silent = $derived((b.text?.flow.content ?? []).filter((block: any) => block.type === "picture" && !block.attrs.description).length);
  const ranges = $derived(range.trim() ? readPages(range) : []);
  // One stretch of pages is enough here.
  const wrong = $derived(ranges === null || ranges.length > 1 || (ranges.length === 1 && ranges[0][0] > (r.book?.pages.length ?? 0)));

  onMount(() => {
    guard(async () => {
      await loadText();
      ({ options, details, title } = $state.snapshot(b.text!) as { options: Options; details: Details; title: string });
      if (options.range) range = options.range[0] === options.range[1] ? String(options.range[0]) : options.range.join("-");
    })();
    loadFonts();
    return forgetText;
  });

  function choose(kind: string) {
    if (kinds.includes(kind)) {
      kinds = kinds.filter((k) => k !== kind);
      if (shown === kind) shown = kinds[0] ?? kind;
    } else {
      kinds = [...kinds, kind];
      shown = kind;
    }
  }

  const set = guard(async (part: Partial<Options>) => {
    Object.assign(options!, part);
    await invoke("set_options", { options: $state.snapshot(options) });
  });
  const setRange = () => {
    if (!wrong) set({ range: ranges!.length ? [ranges![0][0], Math.min(ranges![0][1], r.book!.pages.length)] : null });
  };
  const keep = guard(() => invoke("set_details", { details: $state.snapshot(details) }));
  const rename = guard(async () => {
    const { path } = app.open!;
    const name = title.trim();
    if (!name) return void (title = app.open!.title);
    await invoke("rename_book", { path, title: name });
    renamed(path, name);
  });

  /** Asks where the files go: one by its name, several into a folder. */
  async function places(): Promise<string[] | null> {
    const base = app.open!.path.replace(/\.alif$/, "");
    if (kinds.length === 1 && kinds[0] !== "images") {
      const path = await pickTarget(base, kinds[0], true);
      return path ? [path] : null;
    }
    const folder = await dialog.open({ directory: true, title: w("chooseFolder"), defaultPath: base.replace(/[\\/][^\\/]*$/, "") });
    if (!folder) return null;
    const line = folder.includes("\\") ? "\\" : "/";
    const paths = kinds.map((kind) => `${folder.replace(/[\\/]$/, "")}${line}${nameOf(app.open!.path)}${kind === "images" ? ` - ${w("pagePictures")}` : `.${kind}`}`);
    replace = await invoke<string[]>("taken", { paths });
    if (replace.length && !(await ask(document.getElementById("replace-files")))) return null;
    return paths;
  }

  const save = guard(async () => {
    if (busy || !kinds.length || wrong) return;
    const paths = await places();
    if (!paths) return;
    busy = true;
    saved = [];
    try {
      await invoke("export", { paths, options: $state.snapshot(options) });
      saved = paths;
    } finally {
      busy = false;
    }
  });

  function onkeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.code === "KeyS" && !document.querySelector("dialog[open]")) {
      e.preventDefault();
      save();
    }
  }
</script>

<svelte:window {onkeydown} />

{#snippet choice(name: string, note: string, key: "title_page" | "contents" | "cover" | "tashkeel")}
  <div class="row"><div><strong>{name}</strong>{#if note}<span class="soft">{note}</span>{/if}</div>
    <Switch on={options![key]} label={name} change={(on) => set({ [key]: on })} /></div>
{/snippet}

<main id="export" class="screen">
  <Waiting />
  {#if options && details && b.look}
    <div class="columns">
      <section id="choose">
        {#if missing}<p class="hard">{w("exportMissing", missing)}</p>{/if}
        {#if doubts}
          <p class="hard"><SpellCheck /><span>{w("exportDoubts", doubts)}</span><button onclick={() => go("review")}>{w("checkThem")}</button></p>
        {/if}
        {#if silent}
          <p class="hard"><ScanEye /><span>{w("exportSilent", silent)}</span><button onclick={() => ((b.describing = true), go("book"))}>{w("describeThem")}</button></p>
        {/if}
        <h2>{w("filesToMake")}</h2>
        <div class="kinds">
          {#each KINDS as [kind, Icon, name, about]}
            <button role="checkbox" aria-checked={kinds.includes(kind)} onclick={() => choose(kind)}>
              <Icon /><span><strong>{w(name)}</strong><span class="soft">{w(about)}</span></span><i class="tick"><Check /></i>
            </button>
          {/each}
        </div>
        <h2>{w("layout")}</h2>
        <div class="kinds" role="radiogroup" aria-label={w("layout")}>
          {#each [[false, "layoutFlow", "layoutFlowMore"], [true, "layoutSame", "layoutSameMore"]] as const as [same, name, about]}
            <button role="radio" aria-checked={options.same_pages === same} onclick={() => set({ same_pages: same })}><span><strong>{w(name)}</strong><span class="soft">{w(about)}</span></span></button>
          {/each}
        </div>
        {@render choice(w("titlePage"), w("inWordAndEpub"), "title_page")}
        {@render choice(w("tableOfContents"), w("contentsMore"), "contents")}
        {@render choice(w("coverPicture"), w("coverMore"), "cover")}
        {@render choice(w("keepTashkeel"), "", "tashkeel")}
        <div class="row"><strong>{w("digits")}</strong>
          <div class="tabs" role="group" aria-label={w("digits")}>
            {#each [["printed", w("digitsPrinted")], ["arabic", w("digitsArabic")], ["latin", w("digitsLatin")]] as [value, name]}
              <button aria-pressed={options.digits === value} onclick={() => set({ digits: value as Options["digits"] })}>{name}</button>
            {/each}
          </div></div>
        <div class="row"><div><strong>{w("pagesToSave")}</strong><span class={["soft", { bad: wrong }]}>{wrong ? w("rangeWrong") : w("rangeMore")}</span></div>
          <input class="short" dir="ltr" bind:value={range} onchange={setRange} placeholder="1-{r.book?.pages.length}" aria-label={w("pagesToSave")} aria-invalid={wrong}></div>
        <h2>{w("aboutBook")}</h2>
        <div class="two">
          <label class="field"><span>{w("bookTitle")}</span><input dir="auto" bind:value={title} onchange={rename}></label>
          {#each FIELDS as field}
            <label class="field"><span>{w(`detail_${field}`)}</span><input dir="auto" bind:value={details[field]} onchange={keep}></label>
          {/each}
        </div>
        <footer>
          {#if saved.length}
            <p role="status"><Check /><bdi>{saved.length === 1 ? w("savedTo", saved[0]) : w("savedAll", saved.length)}</bdi>
              <button onclick={() => showInFolder(saved[0])}><FolderOpen /><span>{w("showInFolder")}</span></button></p>
          {/if}
          <button class="main" disabled={busy || !kinds.length || wrong} onclick={save}><FileDown /><span>{busy ? w("savingNow") : kinds.length > 1 ? w("saveFiles", kinds.length) : w("saveFile")}</span></button>
        </footer>
      </section>
      <section id="look" aria-label={w("preview")}>
        <div class="bar">
          <strong>{w("preview")}</strong>
          {#if kinds.length > 1}
            <div class="tabs" role="group" aria-label={w("preview")}>
              {#each KINDS.filter(([kind]) => kinds.includes(kind)) as [kind, , name]}<button aria-pressed={shown === kind} onclick={() => (shown = kind)}>{w(name)}</button>{/each}
            </div>
          {/if}
          <span class="gap"></span>
          {#if shown === "docx" || shown === "epub"}<button onclick={() => go("book")}>{w("changeLook")}</button>{/if}
        </div>
        {#if kinds.length}
          <Preview kind={shown} {options} look={$state.snapshot(b.look)} {title} {details} />
        {:else}<p class="none">{w("chooseAFile")}</p>{/if}
      </section>
    </div>
  {/if}
</main>

<dialog id="replace-files" aria-labelledby="replace-files-title">
  <form method="dialog">
    <h2 id="replace-files-title">{w("replaceFiles")}</h2>
    <ul>{#each replace as path}<li><bdi>{path}</bdi></li>{/each}</ul>
    <div class="buttons">
      <button value="ok">{w("replaceFilesYes")}</button>
      <button value="" class="main">{w("cancel")}</button>
    </div>
  </form>
</dialog>
