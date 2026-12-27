<script lang="ts">
  // What a file of the chosen kind will look like.
  import { invoke } from "@tauri-apps/api/core";
  import { DOMSerializer, Node } from "prosemirror-model";
  import { tick } from "svelte";
  import { w, watch } from "../app.svelte.ts";
  import { CM, PAPERS, rules, type Look } from "../book/look.ts";
  import { countNotes, showNotes } from "../book/numbers.ts";
  import { schema, TITLES } from "../book/schema.ts";
  import { bookFont, type Details, type Options } from "../book/state.svelte.ts";
  import { pictureOf, r } from "../review/state.svelte.ts";
  import { layOut } from "./paper.ts";

  let { kind, options, look, title, details }: { kind: string; options: Options; look: Look; title: string; details: Details } = $props();

  /** With fewer headings there is no table of contents. Files are made with the same rule. */
  const FEW = 3;

  let place = $state<HTMLElement>();
  let room = $state(0);
  let text = $state("");
  let more = $state(false);
  let blocks = $state.raw<any[][] | null>(null);
  let asked = 0;

  const css = $derived(rules(look, bookFont(), "#preview"));
  const scale = $derived(room ? Math.min(1, room / ((PAPERS[look.paper.size] ?? PAPERS.A4)[0] * CM)) : 1);
  const pages = $derived((r.book?.pages ?? []).filter((_, i) => !options.range || (i + 1 >= options.range[0] && i + 1 <= options.range[1])));

  const load = watch(async (kind: string, options: Options) => {
    const mine = ++asked;
    if (kind === "txt" || kind === "json") {
      const got = await invoke<string>("preview", { json: kind === "json", options });
      if (mine === asked) text = got;
    } else if (kind === "docx" || kind === "epub") {
      const got = await invoke<[any[][], boolean]>("preview_book", { options: { ...options, same_pages: options.same_pages && kind === "docx" } });
      if (mine === asked) [blocks, more] = got;
    }
  });
  $effect(() => void load(kind, $state.snapshot(options)));

  /** An element with some text, which is not read as HTML. */
  function plain(tag: string, name: string, words: string) {
    const made = document.createElement(tag);
    made.className = name;
    made.dir = "auto";
    made.textContent = words;
    return made;
  }

  function draw() {
    if (!blocks || !place) return;
    const docs = blocks.filter((part) => part.length).map((part) => Node.fromJSON(schema, { type: "doc", content: part }));
    const serializer = DOMSerializer.fromSchema(schema);
    const found = new Map<HTMLElement, Node>();
    const parts = docs.map((doc) => {
      const box = document.createElement("div");
      box.append(serializer.serializeFragment(doc.content));
      const notes = countNotes(doc, false);
      box.querySelectorAll<HTMLElement>("sup.note").forEach((sign, i) => found.set(sign, notes[i].node));
      let count = 0;
      for (const block of box.children as Iterable<HTMLElement & HTMLCollection>) {
        count = (block as HTMLElement).dataset.list === "number" ? count + 1 : 0;
        if (count) (block as HTMLElement).dataset.n = `${count}.`;
      }
      return [...box.children] as HTMLElement[];
    });
    const front: HTMLElement[][] = [];
    if (options.title_page) {
      front.push([plain("h1", "heading1 title", title), ...[details.author, details.editor, details.volume, details.publisher, details.year].filter((t) => t.trim()).map((t) => plain("p", "body by", t))]);
    }
    const heads = docs.flatMap((doc) => {
      const all: HTMLElement[] = [];
      doc.descendants((node) => {
        const level = TITLES.indexOf(node.attrs.style) + 1;
        if (level && node.textContent.trim()) {
          const entry = plain("p", "body entry", node.textBetween(0, node.content.size, "", " ").trim());
          entry.style.paddingInlineStart = `calc(${(level - 1) * 1.5}em)`;
          all.push(entry);
        }
        return node.isBlock && !node.inlineContent;
      });
      return all;
    });
    if (options.contents && heads.length >= FEW) front.push(heads);
    if (kind === "docx") {
      const { running, numbers, notes_by_page } = look.paper;
      layOut(place, { parts: [...front, ...parts], notes: found, title, running: running && !!title.trim(), numbers, byPage: notes_by_page || options.same_pages, titled: options.title_page });
      return;
    }
    // An e-reader shows one long text, with the notes behind it.
    const notes = [...found].map(([sign, node], i) => {
      const n = sign.dataset.mark ?? `(${i + 1})`;
      sign.dataset.n = n;
      return showNotes([{ node, sign: n }]);
    });
    place.replaceChildren(...front.flat(), ...parts.flat(), ...notes);
  }

  $effect(() => {
    // Everything the sheets depend on.
    void [blocks, css, scale, kind, title, JSON.stringify(details), options.title_page, options.contents];
    let gone = false;
    // The new rules and letters have to be there before anything is measured.
    tick().then(() => document.fonts.ready).then(() => (gone ? undefined : watch(draw)()));
    return () => (gone = true);
  });
</script>

<svelte:head>{@html `<style>${css}</style>`}</svelte:head>

<div class="desk">
  <div class="fit" bind:clientWidth={room}></div>
  {#if kind === "docx" || kind === "epub"}
    <div id="preview" class={["paper", { reader: kind === "epub" }]} style:--s={kind === "epub" ? 0.95 : Math.max(0.25, scale)} bind:this={place} inert></div>
    {#if more}<p class="none">{w("previewPart")}</p>{/if}
  {:else if kind === "txt" || kind === "json"}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <pre dir={kind === "json" ? "ltr" : "auto"} tabindex="0">{text}</pre>
  {:else}
    {#each pages as page (page.id)}
      <img class="leaf scan" loading="lazy" src={pictureOf(page.id)} alt={w("pageOf", page.position + 1, r.book!.pages.length)} style:aspect-ratio="{page.width} / {page.height}">
    {/each}
  {/if}
</div>
