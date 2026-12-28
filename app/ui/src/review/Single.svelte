<script lang="ts">
  // The doubtful words of the book, one at a time.
  import BookmarkPlus from "@lucide/svelte/icons/bookmark-plus";
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import { w } from "../app.svelte.ts";
  import { doubtsLeft, nextDoubt } from "./checks.ts";
  import Crop from "./Crop.svelte";
  import { r, wordNow } from "./state.svelte.ts";
  import { choices, choose, keepWord, learn, putWord } from "./words.ts";

  const left = $derived(doubtsLeft());
  const now = $derived(wordNow());
  const offered = $derived(choices().slice(0, 3));
  let typed = $state("");
  let side: HTMLElement;

  $effect(() => {
    typed = now?.spot.text ?? "";
  });
  // Enter keeps the word that is shown, so it must not press the button that was used for the one before.
  $effect(() => {
    void [r.line, r.word];
    side.focus({ preventScroll: true });
  });
  // Words that were taken back come on top of those there were.
  $effect(() => {
    r.start = Math.max(r.start, left);
  });
  // It begins with the first word in doubt from here on.
  $effect(() => {
    if (left && !now?.spot.doubt) nextDoubt();
  });

  const roomy = $derived.by(() => {
    if (!now) return null;
    const { x0, y0, x1, y1 } = now.line.bbox;
    const more = 0.3 * (y1 - y0);
    return { x0: Math.max(0, x0 - more), y0: Math.max(0, y0 - more), x1: Math.min(r.page!.width, x1 + more), y1: Math.min(r.page!.height, y1 + more) };
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (it is where the keys go) -->
<section id="single" aria-label={w("viewWords")} tabindex="-1" bind:this={side}>
  {#if !left}
    <div class="finish"><CircleCheck /><h2>{w("noDoubtsLeft")}</h2><p class="soft">{w("noDoubtsMore")}</p></div>
  {:else if now?.spot.doubt && roomy}
    {const line = $derived(now.line)}
    {const spot = $derived(now.spot)}
    <div class="steps"><progress max={r.start} value={r.start - left} aria-label={w("left", left)}></progress><span role="status">{w("left", left)}</span></div>
    <Crop box={roomy} marks={[{ spot: `${line.id},${r.word}`, across: spot.across, now: true }]} />
    <p class="reading" dir="auto">{line.text.slice(0, spot.start)}<mark>{spot.text}</mark>{line.text.slice(spot.end)}</p>
    <div class="choices">
      {#each offered as other, i}
        <button onclick={() => choose(i + 1)}><kbd>{i + 1}</kbd><strong>{other}</strong></button>
      {/each}
      <button onclick={() => keepWord()}><kbd>Enter</kbd><strong>{spot.text}</strong><span class="soft">{w("keepWord")}</span></button>
    </div>
    <label class="field">{w("orType")}
      <input class="naskh" dir="auto" spellcheck="false" autocomplete="off" bind:value={typed}
        onkeydown={(e) => { if (e.key === "Enter" && !e.isComposing) { e.stopPropagation(); putWord(typed); } }}>
    </label>
    <div class="bar">
      <button onclick={() => nextDoubt()}>{w("later")}</button>
      <button onclick={() => learn()}><BookmarkPlus />{w("learn")}</button>
    </div>
  {/if}
</section>
