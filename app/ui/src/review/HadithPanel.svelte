<script lang="ts">
  // A hadith as the book has it, and as its first source does.
  import { w } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import { r, type Hadith } from "./state.svelte.ts";

  let { hadith }: { hadith: Hadith } = $props();
  const close = () => (r.panel = null);
</script>

<Dialog title={w("hadithTitle")} {close}>
  <p class="said" dir="rtl" lang="ar">{hadith.lines.map((i) => r.page?.lines[i]?.text).join(" ")}</p>
  <h3>{w("hadithSource", hadith.sources[0].book, hadith.sources[0].number)}</h3>
  <p class="said" dir="rtl" lang="ar">{#each hadith.words as [word, same]}{#if same}{word}{:else}<mark>{word}</mark>{/if}{" "}{/each}</p>
  <p class="soft">{w("hadithNote")}</p>
  <footer><button class="main" onclick={close}>{w("close")}</button></footer>
</Dialog>
