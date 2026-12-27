<script lang="ts">
  // The pages of the book as sheets of paper: their order on one side, and the picture of one of them on the other.
  import { r } from "../review/state.svelte.ts";
  import Waiting from "../review/Waiting.svelte";
  import Bench from "./Bench.svelte";
  import { onKey } from "./keys.ts";
  import Sorter from "./Sorter.svelte";
</script>

<svelte:window onkeydown={onKey} />

<main id="pages" class="screen">
  <Waiting />
  {#if r.book && r.page}
    <div class="halves"><Sorter /><Bench /></div>
  {/if}
</main>
