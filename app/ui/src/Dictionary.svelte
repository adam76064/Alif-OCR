<script lang="ts">
  // The words the person taught the app.
  import X from "@lucide/svelte/icons/x";
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { guard, w } from "./app.svelte.ts";
  import { reload, r } from "./review/state.svelte.ts";

  let words = $state.raw<string[]>([]);
  let word = $state("");

  const refresh = async () => (words = await invoke("dictionary"));
  onMount(guard(refresh));

  const add = guard(async () => {
    if (!word.trim()) return;
    // Several words can be pasted at once.
    for (const one of word.trim().split(/[\s,،]+/)) await invoke("learn", { word: one });
    word = "";
    await refresh();
    if (r.book) await reload();
  });
  const forget = guard(async (word: string) => {
    await invoke("forget_word", { word });
    await refresh();
  });
</script>

<div class="dictionary">
  <strong>{w("setDictionary")}</strong>
  <p class="soft">{w(words.length ? "dictionaryMore" : "dictionaryEmpty")}</p>
  <form onsubmit={(e) => { e.preventDefault(); add(); }}>
    <input dir="auto" spellcheck="false" autocomplete="off" bind:value={word} aria-label={w("newWord")} placeholder={w("newWord")}>
    <button disabled={!word.trim()}>{w("addWord")}</button>
  </form>
  <ul>
    {#each words as word (word)}
      <li><bdi>{word}</bdi><button class="icon" aria-label={w("forgetWord", word)} title={w("forgetWord", word)} onclick={() => forget(word)}><X /></button></li>
    {/each}
  </ul>
</div>
