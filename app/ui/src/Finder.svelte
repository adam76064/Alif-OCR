<script lang="ts">
  import Search from "@lucide/svelte/icons/search";
  import { actions } from "./actions.ts";
  import { app, w } from "./app.svelte.ts";
  import Dialog from "./Dialog.svelte";

  let search = $state("");
  let at = $state(0);
  const found = $derived(actions().filter((a) => search.trim().toLowerCase().split(/\s+/).every((part) => a.name.toLowerCase().includes(part))));

  function run(i: number) {
    const action = found[i];
    if (!action) return;
    app.finder = false;
    action.run();
  }

  function keys(e: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step && found.length) {
      e.preventDefault();
      at = (at + step + found.length) % found.length;
      document.getElementById(`found-${at}`)?.scrollIntoView({ block: "nearest" });
    }
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      run(at);
    }
  }
</script>

<Dialog title={w("findAction")} close={() => (app.finder = false)}>
  <label class="search">
    <Search />
    <input data-first bind:value={search} oninput={() => (at = 0)} onkeydown={keys} placeholder={w("findActionHint")} aria-label={w("findAction")}
      role="combobox" aria-expanded="true" aria-controls="found" aria-activedescendant="found-{at}" autocomplete="off" />
  </label>
  <div id="found" role="listbox" aria-label={w("findAction")}>
    {#each found as { name, icon: Icon, keys }, i}
      <button id="found-{i}" role="option" aria-selected={i === at} tabindex="-1" onclick={() => run(i)}>
        <Icon /><span>{name}</span><span class="gap"></span>{#if keys}<kbd dir="ltr">{keys}</kbd>{/if}
      </button>
    {:else}
      <p class="none">{w("nothingFound")}</p>
    {/each}
  </div>
</Dialog>
