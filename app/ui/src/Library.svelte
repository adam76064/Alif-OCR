<script lang="ts">
  import Ellipsis from "@lucide/svelte/icons/ellipsis";
  import Pause from "@lucide/svelte/icons/pause";
  import Play from "@lucide/svelte/icons/play";
  import Plus from "@lucide/svelte/icons/plus";
  import Search from "@lucide/svelte/icons/search";
  import Upload from "@lucide/svelte/icons/upload";
  import { app, guard, nameOf, w, type Book } from "./app.svelte.ts";
  import Cover from "./Cover.svelte";
  import Dialog from "./Dialog.svelte";
  import { cleanOnly, newBook, openOther, trySamples } from "./files.ts";
  import { remove, rename, setPaused, show, stateOf, titleOf } from "./library.ts";
  import { openBook } from "./review/book.ts";
  import { t } from "./team/team.svelte.ts";
  import Users from "@lucide/svelte/icons/users";

  let { dropping }: { dropping: boolean } = $props();
  let filter = $state("all");
  let search = $state("");
  let menu = $state<string | null>(null);
  let renaming = $state<Book | null>(null);
  let newName = $state("");

  const plain = (text: string) => text.toLowerCase().replace(/[\u064B-\u0652\u0670\u0640]/g, "").replace(/[أإآ]/g, "ا");
  const library = $derived(app.library);
  const queue = $derived(library?.queue.books.flatMap((p) => library.books.find((b) => b.path === p) ?? []) ?? []);
  const fits = (b: Book) => {
    const { kind } = stateOf(b);
    const right = filter === "all" || (filter === "done") === (kind === "done");
    return right && plain(titleOf(b)).includes(plain(search.trim()));
  };
  const books = $derived(library?.books.filter(fits) ?? []);

  /** Tells books with the same title apart: their file, and when they were changed. */
  const namesake = (b: Book) => {
    if (!library?.books.some((other) => other !== b && titleOf(other) === titleOf(b))) return null;
    const day = new Date(b.changed * 1000).toLocaleString(`${app.settings.language ?? "en"}-u-nu-latn`, { dateStyle: "medium", timeStyle: "short" });
    return [nameOf(b.path), day];
  };

  function openMenu(path: string) {
    menu = menu === path ? null : path;
  }

  /** The menu is used with the arrow keys, and closes when something else is done. */
  function menuKeys(e: KeyboardEvent) {
    const items = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("[role=menuitem]")];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) {
      e.preventDefault();
      items[(at + step + items.length) % items.length].focus();
    }
    if (e.key === "Escape") {
      const button = (e.currentTarget as HTMLElement).parentElement?.querySelector<HTMLElement>(".more");
      menu = null;
      button?.focus();
    }
  }
  const first = (el: HTMLElement) => el.querySelector<HTMLElement>("[role=menuitem]")?.focus();
  const act = (work: () => unknown) => () => {
    menu = null;
    work();
  };

  const saveName = guard(async (e: SubmitEvent) => {
    e.preventDefault();
    const book = renaming!;
    renaming = null;
    if (newName.trim() && newName.trim() !== titleOf(book)) await rename(book, newName.trim());
  });
</script>

<svelte:window onclick={(e) => !(e.target as Element).closest?.(".menu, .more") && (menu = null)} />

<main class="screen">
  <div class="wrap">
    <div id="drop" class={{ dropping }}>
      <div>
        <Upload />
        <div><h2>{w(dropping ? "dropNow" : "dropHere")}</h2><p>{w("dropMore")}</p></div>
      </div>
      <button class="main" onclick={newBook}><Plus />{w("newBook")}</button>
    </div>

    {#if queue.length}
      {const now = $derived(stateOf(queue[0]))}
      <section id="queue" aria-label={w("readingNow")}>
        <div class="words">
          <strong>{w(library?.queue.paused ? "pausedNow" : "readingBook")}: <bdi>{titleOf(queue[0])}</bdi></strong>
          <span>{now.text}</span>
        </div>
        <progress max={now.total} value={now.done} aria-label={w("readingNow")}></progress>
        {#if queue[1]}
          <span class="soft">{w("nextBook")}: <bdi>{titleOf(queue[1])}</bdi>{queue.length > 2 ? ` +${queue.length - 2}` : ""}</span>
        {/if}
        <button onclick={() => setPaused(!library?.queue.paused)}>
          {#if library?.queue.paused}<Play />{w("goOnReading")}{:else}<Pause />{w("pause")}{/if}
        </button>
      </section>
    {/if}

    <div class="bar">
      <div class="tabs" role="group" aria-label={w("show")}>
        {#each [["all", "all"], ["todo", "toCheckBooks"], ["done", "checkedBooks"]] as [id, name]}
          <button aria-pressed={filter === id} onclick={() => (filter = id)}>{w(name)}</button>
        {/each}
      </div>
      <label class="search"><Search /><input bind:value={search} placeholder={w("searchBooks")} aria-label={w("searchBooks")} /></label>
      <span class="gap"></span>
      <button onclick={() => ((app.problem = null), (t.panel = "join"))}><Users />{w("joinTeam")}</button>
      <button onclick={openOther}>{w("openOther")}</button>
      <button onclick={cleanOnly}>{w("cleanOnly")}</button>
    </div>

    <ul id="books">
      {#each books as book (book.path)}
        {const now = $derived(stateOf(book))}
        <li>
          <button class="book" onclick={() => openBook(book.path)} disabled={!book.book} title={book.path}>
            <Cover title={titleOf(book)} />
            <span class="about">
              <strong><bdi>{titleOf(book)}</bdi></strong>
              {#if book.book}<span class="soft">{w("bookPages", book.book.pages + book.unopened)}{#if book.shared} <span class="shared"><Users />{w("teamShared")}</span>{/if}</span>{/if}
              {#each namesake(book) ?? [] as part}<span class="soft"><bdi>{part}</bdi></span>{/each}
              {#if now.kind === "busy" || now.done < now.total}<progress max={now.total} value={now.done} aria-label={now.text}></progress>{/if}
              <span class="state {now.kind}">{now.text}</span>
            </span>
          </button>
          <button class="icon more" aria-label={w("moreOf", titleOf(book))} title={w("more")} aria-haspopup="menu"
            aria-expanded={menu === book.path} onclick={() => openMenu(book.path)}><Ellipsis /></button>
          {#if menu === book.path}
            <!-- svelte-ignore a11y_interactive_supports_focus (its items have the focus) -->
            <div class="menu" role="menu" aria-label={titleOf(book)} onkeydown={menuKeys} {@attach first}>
              {#if book.book}
                <button role="menuitem" onclick={act(() => openBook(book.path))}>{w("open")}</button>
                <button role="menuitem" onclick={act(() => ([renaming, newName] = [book, titleOf(book)]))}>{w("rename")}</button>
              {/if}
              <button role="menuitem" onclick={act(() => show(book.path))}>{w("showFile")}</button>
              <button role="menuitem" class="bad" onclick={act(() => remove(book))}>{w(book.elsewhere ? "offList" : "remove")}</button>
            </div>
          {/if}
        </li>
      {:else}
        {#if library?.books.length}
          <li class="none">{w("noFit")}</li>
        {:else if library}
          <li class="none">
            <p>{w("noBooks")}</p>
            <div class="buttons">
              <button onclick={trySamples}>{w("trySamples")}</button>
              <button onclick={() => (app.tour = true)}>{w("showAround")}</button>
            </div>
          </li>
        {/if}
      {/each}
    </ul>
  </div>
</main>

{#if renaming}
  <Dialog title={w("bookName")} close={() => (renaming = null)}>
    <form onsubmit={saveName}>
      <input data-first dir="auto" bind:value={newName} aria-label={w("bookName")} />
      <footer>
        <button class="main" disabled={!newName.trim()}>{w("renameYes")}</button>
        <button type="button" onclick={() => (renaming = null)}>{w("cancel")}</button>
      </footer>
    </form>
  </Dialog>
{/if}
