<script lang="ts">
  // What the team wants to tell above the book: only what this person can do something about.
  import CloudOff from "@lucide/svelte/icons/cloud-off";
  import { w } from "../app.svelte.ts";
  import { accept, asking, giveFiles, isOut, removeMember, t, view } from "./team.svelte.ts";

  const now = $derived(view());
  const needed = $derived(t.team?.needed ?? []);
  /** Losing the connection for a moment is nothing to tell. */
  let gone = $state(false);
  const offline = $derived(now?.standing === "offline");
  $effect(() => {
    if (!offline) return void (gone = false);
    const timer = setTimeout(() => (gone = true), 5000);
    return () => clearTimeout(timer);
  });
</script>

{#if t.team}
  {#if !now || isOut()}
    <div class="strip"><span role="status">{w("teamCopy")}</span><button onclick={() => (t.panel = "team")}>{w("team")}</button></div>
  {:else if now.standing === "waiting"}
    <div class="strip"><span role="status">{w("teamWaiting")}</span></div>
  {:else if gone}
    <div class="strip"><CloudOff /><span role="status">{w("teamOffline")}{now.unsent ? ` ${w("teamUnsent", now.unsent)}` : ""}</span></div>
  {/if}
  {#each asking().slice(0, 1) as one (one.id)}
    <div class="strip"><span role="status"><bdi>{one.name}</bdi> {w("teamAsks")}</span>
      <button class="main" onclick={() => accept(one.id)}>{w("letIn")}</button><button onclick={() => removeMember(one.id)}>{w("notIn")}</button></div>
  {/each}
  {#if needed.length}
    <div class="strip"><span role="status">{w("filesNeeded", needed.map((f) => `«${f.name}»`).join(w("comma")))}</span><button class="main" onclick={giveFiles}>{w("chooseFiles")}</button></div>
  {/if}
  {#if t.team.late.length}
    <div class="strip"><span role="status">{w("lateSome", t.team.late.length)}</span><button onclick={() => (t.panel = { late: t.team!.late[0].id })}>{w("lateLook")}</button></div>
  {/if}
{/if}
