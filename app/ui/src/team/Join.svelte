<script lang="ts">
  // Joins the team of a shared book with an invitation or a short code.
  import { invoke } from "@tauri-apps/api/core";
  import { app, change, guard, w } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import { refresh } from "../library.ts";
  import { openBook } from "../review/book.ts";
  import { t } from "./team.svelte.ts";

  let invitation = $state("");
  let name = $state(app.settings.name);
  let busy = $state(false);

  const join = guard(async (e: SubmitEvent) => {
    e.preventDefault();
    busy = true;
    try {
      await change({ name: name.trim() });
      const path = await invoke<string>("join_team", { invitation: invitation.trim(), name: name.trim(), title: w("sharedBook") });
      t.panel = null;
      await refresh();
      await openBook(path);
    } finally {
      busy = false;
    }
  });
</script>

<Dialog title={w("joinTeam")} close={() => (t.panel = null)}>
  {#if app.problem}<p class="bad" role="alert">{app.problem}</p>{/if}
  <form onsubmit={join}>
    <label class="field">{w("joinWith")}<textarea data-first rows="3" dir="ltr" spellcheck="false" bind:value={invitation}></textarea></label>
    <p class="soft">{w("joinMore")}</p>
    <label class="field">{w("yourName")}<input maxlength="60" dir="auto" bind:value={name}></label>
    <footer>
      <button class="main" disabled={busy || !invitation.trim() || !name.trim()}>{w(busy ? "joining" : "joinYes")}</button>
      <button type="button" onclick={() => (t.panel = null)}>{w("cancel")}</button>
    </footer>
  </form>
</Dialog>
