<script lang="ts">
  // What is going on with the book, and the way to go on when pages wait for the person.
  import { app, w } from "../app.svelte.ts";
  import NoteStrip from "../NoteStrip.svelte";
  import TeamStrips from "../team/TeamStrips.svelte";
  import { resume, unread } from "./book.ts";
  import { r } from "./state.svelte.ts";

  const waiting = $derived(r.book && !r.book.reading ? unread() : 0);
  const online = $derived(r.book?.online ?? []);
</script>

<NoteStrip note={app.note ?? (r.marking ? { text: w(r.marking === "text" ? "markTextHow" : "markHow") } : null)} close={() => { app.note = null; r.marking = null; }} />
<TeamStrips />
{#if waiting}
  <div class="strip">
    <span role="status">{w({ lens: "pausedLens", ai: "pausedAi" }[online[0] as string] ?? "paused", waiting)}</span>
    <button class="main" onclick={() => resume(false)}>{w({ lens: "goLens", ai: "goAi" }[online[0] as string] ?? "goOn")}</button>
    {#if online.length}<button onclick={() => resume(true)}>{w(online.includes("screen_ai") ? "goBuiltIn" : "goOffline")}</button>{/if}
  </div>
{/if}
