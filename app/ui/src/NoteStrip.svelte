<script lang="ts">
  import X from "@lucide/svelte/icons/x";
  import { w, type Note } from "./app.svelte.ts";

  let { note, close }: { note: Note; close: () => void } = $props();
</script>

<div class="strip" hidden={!note}>
  <span role="status">{note?.text ?? ""}</span>
  {#if note?.done !== undefined}
    <progress max={note.total} value={note.done} aria-label={note.text}></progress>
  {/if}
  {#if note?.stop}
    <button onclick={note.stop}>{w("stopWork")}</button>
  {:else if note && note.done === undefined}
    <button class="icon" onclick={close} aria-label={w("close")} title={w("close")}><X /></button>
  {/if}
</div>
