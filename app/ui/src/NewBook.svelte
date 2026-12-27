<script lang="ts">
  import Book from "@lucide/svelte/icons/book";
  import Feather from "@lucide/svelte/icons/feather";
  import FileText from "@lucide/svelte/icons/file-text";
  import Lock from "@lucide/svelte/icons/lock";
  import Play from "@lucide/svelte/icons/play";
  import ScrollText from "@lucide/svelte/icons/scroll-text";
  import { invoke } from "@tauri-apps/api/core";
  import { app, inWords, nameOf, toast, usualReader, w, type Reader } from "./app.svelte.ts";
  import { agreeTo } from "./consent.js";
  import Dialog from "./Dialog.svelte";
  import { pickTarget } from "./files.ts";
  import { TONGUES } from "./options.ts";
  import { anyThere, readPages } from "./ranges.ts";
  import Switch from "./Switch.svelte";

  const files = app.files!;
  const { adding } = app;
  const usual = $state.snapshot(app.settings);
  const KINDS = [
    { id: "book", icon: Book, name: "profileBook", more: "profileBookMore" },
    { id: "old", icon: ScrollText, name: "profileOld", more: "profileOldMore" },
    { id: "paper", icon: FileText, name: "profilePaper", more: "profilePaperMore" },
    { id: "hand", icon: Feather, name: "profileHand", more: "profileHandMore" },
  ];

  let kind = $state("book");
  let range = $state("");
  let straight = $state(false);
  let reader = $state<Reader>(usualReader());
  let steps = $state({ ...usual.steps });
  let verses = $state(usual.verses);
  let tongue = $state(usual.tongue);
  let total = $state<number | null>(null);
  let trouble = $state("");
  let busy = $state(false);

  // Files that cannot be opened are told of when they are read.
  const counted = invoke<number>("pages_in", { files }).then((n) => (total = n), (e) => (trouble = inWords(String(e))));

  const readers = $derived(([
    ["offline", "builtIn", "builtInMore", true],
    ["screen_ai", "screenAi", "screenAiMore", app.hasScreenAi],
    ["lens", "lens", "lensMore", usual.lens],
    ["ai", "aiReader", "aiReaderMore", usual.ai],
  ] as [Reader, string, string, boolean][]).filter((r) => r[3]));

  /** A kind only sets the choices below, which can still be changed. */
  function choose(id: string) {
    kind = id;
    const poor = app.hasScreenAi ? "screen_ai" : usual.lens ? "lens" : usualReader();
    reader = id === "old" || id === "hand" ? poor : usualReader();
    steps = { ...usual.steps, split: usual.steps.split && id !== "paper" };
    verses = usual.verses && id !== "hand";
  }

  function keys(e: KeyboardEvent) {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const turn = app.settings.language === "ar" && e.key.match(/Left|Right/) ? -step : step;
    const at = KINDS.findIndex((k) => k.id === kind);
    const next = KINDS[(at + turn + KINDS.length) % KINDS.length].id;
    choose(next);
    document.getElementById(`kind-${next}`)?.focus();
  }

  async function start() {
    trouble = "";
    const only = readPages(range);
    if (!only) return (trouble = w("pagesWrong"));
    if (only.length && total === null) await counted;
    if (total !== null && !anyThere(only, total)) return (trouble = w("pagesNone", total));
    busy = true;
    try {
      const count = () => (only.length ? only.reduce((n, [a, b]) => n + Math.max(0, Math.min(b, total ?? b) - a + 1), 0) : counted.then(() => total));
      if (!(await agreeTo(reader, count))) return;
      if (adding) {
        await invoke("add_pages", { files, only, steps: $state.snapshot(steps), reader, verses });
        app.files = null;
        return toast(w("pagesAdded"));
      }
      const save_to = straight ? await pickTarget(files[0].replace(/\.[^.\\/]*$/, ""), "docx") : null;
      if (straight && !save_to) return;
      await invoke("new_book", { new: { files, only, save_to, steps: $state.snapshot(steps), reader, verses, tongue } });
      app.files = null;
      app.screen = "library";
      toast(w("added"));
    } catch (e) {
      trouble = inWords(String(e));
    } finally {
      busy = false;
    }
  }
</script>

<Dialog title={w(adding ? "addPages" : "newBook")} close={() => (app.files = null)} wide>
  <div class="filed">
    <FileText />
    <div>
      <strong><bdi>{nameOf(files[0])}</bdi></strong>
      <span class="soft">
        {files.length > 1 ? `${w("filesTogether", files.length)}. ` : ""}{total === null ? (trouble ? "" : w("counting")) : w("bookPages", total)}
      </span>
    </div>
    <label>{w("pagesToRead")}<input bind:value={range} placeholder={w("pagesHint")} dir="auto" /></label>
  </div>
  <h3 id="what">{w("whatIsIt")}</h3>
  <div class="profiles" role="radiogroup" aria-labelledby="what">
    {#each KINDS as { id, icon: Icon, name, more }}
      <button id="kind-{id}" role="radio" aria-checked={kind === id} tabindex={kind === id ? 0 : -1} onclick={() => choose(id)} onkeydown={keys}>
        <Icon /><strong>{w(name)}</strong><span class="soft">{w(more)}</span>
      </button>
    {/each}
  </div>
  <div class="row" hidden={adding}>
    <div><strong>{w("tongue")}</strong><span class="soft">{w("tongueMore")}</span></div>
    <div class="tabs" role="group" aria-label={w("tongue")}>
      {#each TONGUES as [id, name]}<button aria-pressed={tongue === id} onclick={() => (tongue = id)}>{w(name)}</button>{/each}
    </div>
  </div>
  <div class="row" hidden={adding}>
    <div><strong>{w("straight")}</strong><span class="soft">{w("straightMore")}</span></div>
    <Switch on={straight} label={w("straight")} change={(on) => (straight = on)} />
  </div>
  <details>
    <summary>{w("moreChoices")}</summary>
    <div class="two">
      <fieldset>
        <legend>{w("usesReader")}</legend>
        {#each readers as [id, name, more]}
          <label class="check"><input type="radio" name="new-reader" value={id} bind:group={reader} /><span>{w(name)}<small>{w(more)}</small></span></label>
        {/each}
      </fieldset>
      <fieldset>
        <legend>{w("beforeReading")}</legend>
        <label class="check"><input type="checkbox" bind:checked={steps.split} /><span>{w("setSplit")}</span></label>
        <label class="check"><input type="checkbox" bind:checked={steps.flatten} /><span>{w("flatten")}<small>{w("flattenMore")}</small></span></label>
        <label class="check"><input type="checkbox" bind:checked={steps.straighten} /><span>{w("setStraighten")}</span></label>
        <label class="check"><input type="checkbox" bind:checked={steps.trim} /><span>{w("setTrim")}</span></label>
        <label class="check"><input type="checkbox" bind:checked={verses} /><span>{w("setVerses")}</span></label>
      </fieldset>
    </div>
  </details>
  <p class="soft where"><Lock />{w(reader === "lens" || reader === "ai" ? "goesOut" : "staysHere")}</p>
  {#if trouble}<p class="bad" role="alert">{trouble}</p>{/if}
  <footer>
    <button class="main" data-first disabled={busy} onclick={start}><Play />{w(adding ? "addPages" : "startReading")}</button>
    <button onclick={() => (app.files = null)}>{w("cancel")}</button>
  </footer>
</Dialog>
