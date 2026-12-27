<script lang="ts">
  // The pages of the book, small. Their pictures are fetched when they come into sight.
  import Check from "@lucide/svelte/icons/check";
  import { guard, w } from "../app.svelte.ts";
  import { findings } from "./checks.ts";
  import { r, show, thumb, type PageInfo } from "./state.svelte.ts";

  const state = (p: PageInfo) =>
    p.error ? "failed" : p.wanted ? "waiting" : p.done ? "done" : p.doubts || findings(p).length ? "todo" : "clean";
  const go = guard(show);

  function follow(button: HTMLElement) {
    if (button.ariaCurrent) button.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
</script>

<ol id="strip" aria-label={w("pages")}>
  {#each r.book!.pages as p, i (p.id)}
    {const now = $derived(state(p))}
    <li>
      <button aria-current={p.id === r.page?.id ? "page" : undefined} aria-label="{w('page', i + 1)}{w('comma')}{w(`page_${now}`)}" title={w(`page_${now}`)}
        onclick={() => go(p.id)} {@attach follow}>
        <img src={thumb(p.id)} alt="" loading="lazy" decoding="async" style:aspect-ratio="{p.width} / {p.height}">
        <span>{i + 1}<i class={["dot", now]}>{#if now === "done"}<Check />{/if}</i></span>
      </button>
    </li>
  {/each}
</ol>
