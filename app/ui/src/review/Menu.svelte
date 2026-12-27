<script lang="ts">
  // A button that opens a list. The list is the system's own, so it works with every keyboard and screen reader.
  import type { Component } from "svelte";

  let { label, hint = label, options, pick, disabled = false, icon: Icon }:
    { label: string; hint?: string; options: (readonly [string, string])[]; pick: (value: string) => void; disabled?: boolean; icon?: Component } = $props();
</script>

<span class="menu-button" title={hint}>
  {#if Icon}<Icon />{/if}
  <select aria-label={hint} {disabled} onchange={(e) => { const { value } = e.currentTarget; e.currentTarget.value = ""; pick(value); }}>
    <option value="" selected hidden>{label}</option>
    {#each options as [value, name]}<option {value}>{name}</option>{/each}
  </select>
</span>
