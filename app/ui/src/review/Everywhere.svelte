<script lang="ts">
  // Changes a word that is in doubt in many places, after a look at each of them.
  import ArrowDown from "@lucide/svelte/icons/arrow-down";
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { toast, w, watch } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import { lookAgain } from "./checks.ts";
  import type { Box } from "./spots.ts";
  import { inTurn, partOf, r, reload, saveTyping, wordNow, type Place } from "./state.svelte.ts";
  import { undo } from "./edit.ts";
  import { choices } from "./words.ts";

  let places = $state.raw<(Place & { at: Box | null })[] | null>(null);
  let off = $state<number[]>([]);
  let to = $state("");
  let offered = $state<string[]>([]);
  const page = (id: number) => (r.book?.pages.findIndex((p) => p.id === id) ?? 0) + 1;

  onMount(watch(async () => {
    const { line, spot } = wordNow()!;
    // Without the punctuation around it, which can be another one elsewhere.
    const plain = (word: string) => word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}\p{M}]+$/gu, "");
    offered = choices().map(plain);
    to = offered[0] ?? plain(spot.text);
    places = await invoke("same_doubts", { line: line.id, word: spot.read });
  }));

  const close = () => (r.panel = null);
  const fix = inTurn(async () => {
    const chosen = places!.filter((_, i) => !off.includes(i)).map(({ page, line, nth }) => ({ page, line, nth }));
    if (!chosen.length || !to.trim()) return;
    await saveTyping();
    const left = await invoke<number>("fix_words", { places: chosen, to: to.trim() });
    close();
    await reload();
    lookAgain([...new Set(chosen.map((c) => c.page))]);
    toast(left ? w("teamLeft", left) : w("placesChanged", chosen.length), undo);
  });
</script>

{#if places}
  <Dialog title={w("everywhereTitle")} {close}>
    <div class="swap">
      <bdi class="naskh">{places[0]?.here}</bdi><ArrowDown />
      <input data-first class="naskh" dir="auto" spellcheck="false" autocomplete="off" aria-label={w("changeTo")} bind:value={to}>
      {#if offered.length > 1}
        <div class="bar">{#each offered as other}<button class="naskh" aria-pressed={other === to} onclick={() => (to = other)}>{other}</button>{/each}</div>
      {/if}
    </div>
    <ul class="places">
      {#each places as place, i}
        <li><label>
          <input type="checkbox" checked={!off.includes(i)} onchange={(e) => (off = e.currentTarget.checked ? off.filter((n) => n !== i) : [...off, i])}>
          {#if place.at}<img src={partOf(place.page, place.at)} alt="" loading="lazy">{/if}
          <span class="naskh" dir="auto">{place.before.slice(-25)}<mark>{place.here}</mark>{place.after.slice(0, 25)}</span>
          <span class="soft">{w("page", page(place.page))}</span>
        </label></li>
      {/each}
    </ul>
    <footer>
      <button class="main" disabled={!to.trim() || off.length === places.length} onclick={fix}>{w("changeTicked", places.length - off.length)}</button>
      <button onclick={close}>{w("cancel")}</button>
    </footer>
  </Dialog>
{/if}
