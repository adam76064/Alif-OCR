<script lang="ts">
  // The pages of the book, small. Their pictures are fetched when they come into sight.
  import FileQuestionMark from "@lucide/svelte/icons/file-question-mark";
  import Lock from "@lucide/svelte/icons/lock";
  import Check from "@lucide/svelte/icons/check";
  import { guard, w } from "../app.svelte.ts";
  import { closed, holder, isTaken, wantsSecond } from "../team/team.svelte.ts";
  import { findings } from "./checks.ts";
  import { r, show, thumb, type PageInfo } from "./state.svelte.ts";

  const state = (p: PageInfo) =>
    p.error ? "failed" : p.wanted || p.waiting ? "waiting" : p.done ? (wantsSecond(p.id) ? "second" : "done") : p.doubts || findings(p).length ? "todo" : "clean";
  const go = guard(show);

  function follow(button: HTMLElement) {
    if (button.ariaCurrent) button.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
</script>

<ol id="strip" aria-label={w("pages")}>
  {#each r.book!.pages as p, i (p.id)}
    {const now = $derived(state(p))}
    <li>
      <button data-page={p.id} aria-current={p.id === r.page?.id ? "page" : undefined} aria-label="{w('page', i + 1)}{w('comma')}{w(`page_${now}`)}" title={isTaken(p.id) ? closed(p.id) : w(`page_${now}`)}
        onclick={() => go(p.id)} {@attach follow}>
        {#if p.blank}<i class="blank" style:aspect-ratio="{p.width} / {p.height}"><FileQuestionMark /></i>
        {:else}<img src={thumb(p.id)} alt="" loading="lazy" decoding="async" style:aspect-ratio="{p.width} / {p.height}">{/if}
        <span>{i + 1}<i class={["dot", now]}>{#if now === "done"}<Check />{/if}</i></span>
        {#if holder(p.id)}<span class="who"><Lock /><bdi>{holder(p.id)!.name}</bdi></span>{:else if isTaken(p.id)}<span class="who"><Lock /></span>{/if}
      </button>
    </li>
  {/each}
</ol>
