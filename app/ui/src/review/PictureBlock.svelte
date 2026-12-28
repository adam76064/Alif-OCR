<script lang="ts">
  // A picture in the page: whether it is saved, and with which picture in its place.
  import { w } from "../app.svelte.ts";
  import Crop from "./Crop.svelte";
  import { describePicture, format, pastePicture, pictureAsPrinted, pictureFromFile, searchPicture } from "./edit.ts";
  import type { Line } from "./spots.ts";
  import { goTo, ownPicture, r } from "./state.svelte.ts";

  let { line }: { line: Line } = $props();

  const kept = $derived(line.role === "figure");
  const wide = $derived(line.bbox.x1 - line.bbox.x0);
  const share = $derived((100 * wide) / r.page!.width);
  const size = (a: number, b: number) => w("size", Math.round(a), Math.round(b));
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (its buttons can be reached) -->
<div class={["figure", { out: !kept }]} data-line={line.id} onclick={() => r.line !== line.id && goTo(line.id)}>
  {#if line.better}
    <img src={ownPicture(line.better.id)} alt={line.description?.text || w("picture")} style:width="{share}%">
    <small>{w("pictureSizes", size(line.better.width, line.better.height), size(wide, line.bbox.y1 - line.bbox.y0))}</small>
  {:else}
    <Crop box={line.bbox} width={share} />
  {/if}
  {#if kept && line.description}
    <p class="soft">{#if line.description.decoration}{w("decoration")}{:else}<bdi>{line.description.text}</bdi>{/if}</p>
  {/if}
  <div class="bar">
    <button onclick={() => format({ role: kept ? "header" : "figure" }, [line.id])}>{w(kept ? "pictureOut" : "pictureBack")}</button>
    {#if kept}
      <button onclick={() => describePicture(line)}>{w("describe")}</button>
      <button disabled={r.busy} onclick={() => searchPicture(line.id)}>{w("pictureSearch")}</button>
      <button onclick={() => pastePicture(line.id)}>{w("picturePaste")}</button>
      <button onclick={() => pictureFromFile(line.id)}>{w("pictureFile")}</button>
      {#if line.better}<button onclick={() => pictureAsPrinted(line.id)}>{w("pictureAsPrinted")}</button>{/if}
    {/if}
  </div>
</div>
