<script lang="ts">
  // A few colours that look well in print, and any other one.
  import { w } from "../app.svelte.ts";

  let { label, now, pick }: { label: string; now: string | null; pick: (color: string | null) => void } = $props();
  const COLOURS: [string | null, string][] = [[null, "black"], ["#9c2f22", "red"], ["#21397f", "blue"], ["#3f5a3c", "green"], ["#8a5f10", "gold"]];
  const other = $derived(now && !COLOURS.some(([c]) => c === now) ? now : null);
</script>

<span class="colours" role="group" aria-label={label}>
  {#each COLOURS as [color, name]}
    <button class="colour" type="button" style:--c={color ?? "#1b1a17"} aria-pressed={now === color} aria-label="{label}: {w(name)}" title={w(name)} onmousedown={(e) => e.preventDefault()} onclick={() => pick(color)}></button>
  {/each}
  <input type="color" class={{ on: other }} value={other ?? "#7a4a8c"} aria-label="{label}: {w('otherColour')}" title={w("otherColour")} onchange={(e) => pick(e.currentTarget.value)}>
</span>
