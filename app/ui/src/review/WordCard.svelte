<script lang="ts">
  // The chosen word: how it looks on the page, what it may be, and what to do with it.
  import BookmarkPlus from "@lucide/svelte/icons/bookmark-plus";
  import Check from "@lucide/svelte/icons/check";
  import MousePointerClick from "@lucide/svelte/icons/mouse-pointer-click";
  import Replace from "@lucide/svelte/icons/replace";
  import { invoke } from "@tauri-apps/api/core";
  import { w, watch } from "../app.svelte.ts";
  import Crop from "./Crop.svelte";
  import { r, wordNow } from "./state.svelte.ts";
  import { choices, choose, keepWord, learn, putWord } from "./words.ts";

  const now = $derived(wordNow());
  const offered = $derived(choices());
  let typed = $state("");
  let same = $state(0);
  let older = $state<string[]>([]);

  $effect(() => {
    typed = now?.spot.text ?? "";
  });

  // How often the word is in doubt in the book, once the person stays with it for a moment.
  $effect(() => {
    same = 0;
    if (!now?.spot.doubt) return;
    const args = { line: now.line.id, word: now.spot.read };
    const timer = setTimeout(watch(async () => {
      const found = await invoke<unknown[]>("same_doubts", args);
      if (r.line === args.line) same = found.length;
    }), 150);
    return () => clearTimeout(timer);
  });

  const line = $derived(now?.line);
  $effect(() => {
    older = [];
    // A line nobody changed has no other texts.
    if (!line || line.text === line.ocr_text) return;
    const { id } = line;
    const timer = setTimeout(watch(async () => {
      const texts = await invoke<string[]>("history", { line: id });
      if (r.line === id) older = texts;
    }), 150);
    return () => clearTimeout(timer);
  });

  const box = $derived.by(() => {
    if (!now) return null;
    const { y0, y1 } = now.line.bbox;
    const [x0, x1] = now.spot.across;
    const more = 0.15 * (y1 - y0);
    return { x0: Math.max(0, x0 - more), y0: Math.max(0, y0 - more), x1: Math.min(r.page!.width, x1 + more), y1: Math.min(r.page!.height, y1 + more) };
  });
</script>

{#if now && box}
  <div class="card">
    <span class="soft">{w("onThePage")}</span>
    <div class="paper"><Crop {box} width={Math.min(100, (30 * (box.x1 - box.x0)) / (box.y1 - box.y0))} /></div>
    {#if offered.length}
      <ol class="guesses" aria-label={w("choices")}>
        {#each offered as other, i}
          <li><button onclick={() => choose(i + 1)}><kbd title="Alt+{i + 1}">{i + 1}</kbd><span class="naskh" dir="auto">{other}</span></button></li>
        {/each}
      </ol>
    {/if}
    <label class="field">{w("inTheText")}
      <input class="naskh" dir="auto" spellcheck="false" autocomplete="off" bind:value={typed}
        onkeydown={(e) => { if (e.key === "Enter" && !e.isComposing) putWord(typed); }}>
    </label>
    {#if typed.trim() !== now.spot.text}
      <button class="main" onclick={() => putWord(typed)}><Check />{w("saveWord")}</button>
    {:else if now.spot.doubt}
      <button title="Alt+0" onclick={() => keepWord()}><Check />{w("asRead")}</button>
    {/if}
    {#if now.spot.doubt}
      {#if same > 1}<button onclick={() => (r.panel = { kind: "everywhere" })}><Replace />{w("everywhere", same)}</button>{/if}
      <button onclick={() => learn()}><BookmarkPlus />{w("learn")}</button>
    {/if}
    {#if older.length}
      <details>
        <summary>{w("history")}</summary>
        <ul class="older">{#each older as text}<li class="naskh" dir="auto">{text}</li>{/each}</ul>
      </details>
    {/if}
  </div>
{:else}
  <div class="empty"><MousePointerClick /><p>{w("clickWord")}</p></div>
{/if}
