<script lang="ts">
  // How every kind of text looks in the whole book, and the paper.
  import AlignCenter from "@lucide/svelte/icons/text-align-center";
  import AlignEnd from "@lucide/svelte/icons/text-align-end";
  import AlignJustify from "@lucide/svelte/icons/text-align-justify";
  import AlignStart from "@lucide/svelte/icons/text-align-start";
  import FileDown from "@lucide/svelte/icons/file-down";
  import X from "@lucide/svelte/icons/x";
  import { go } from "../actions.ts";
  import { guard, w } from "../app.svelte.ts";
  import Switch from "../Switch.svelte";
  import Colours from "./Colours.svelte";
  import type { StyleName } from "./look.ts";
  import { STYLES } from "./schema.ts";
  import { b, chooseFont, lookChanged, USUAL_FONT } from "./state.svelte.ts";

  const ALIGNMENTS = [["justify", "alignJustify", AlignJustify], ["start", "alignStart", AlignStart], ["center", "alignCenter", AlignCenter], ["end", "alignEnd", AlignEnd]] as const;

  let shown = $state<StyleName>("body");
  // The kind of text the cursor is in is the one shown.
  $effect(() => {
    if (b.here?.style) shown = b.here.style as StyleName;
  });

  const style = $derived(b.look?.styles[shown]);
  const paper = $derived(b.look?.paper);
  const names = $derived([...new Set([USUAL_FONT, ...(b.fonts?.names ?? []), ...(b.fonts?.chosen ? [b.fonts.chosen] : [])])].sort((x, y) => x.localeCompare(y)));
  const here = (name: string) => name === USUAL_FONT || b.fonts?.names.includes(name);

  function set(change: () => void) {
    change();
    lookChanged();
  }
  const pickFont = guard((name: string) => (shown === "body" ? chooseFont(name || null) : set(() => (style!.font = name || null))));
</script>

{#snippet number(name: string, value: number, min: number, max: number, step: number, change: (value: number) => void)}
  <label class="field">
    <span>{name}<output>{value}</output></span>
    <input type="range" {min} {max} {step} {value} oninput={(e) => { const { value } = e.currentTarget; set(() => change(Number(value))); }}>
  </label>
{/snippet}

<aside id="styles" class={{ open: b.open }} aria-label={w("styles")}>
  {#if style && paper}
    <div class="bar"><h2>{w("styles")}</h2><span class="gap"></span>
      <button class="icon narrow" aria-label={w("close")} title={w("close")} onclick={() => (b.open = false)}><X /></button></div>
    <label class="field"><span>{w("kindOfText")}</span>
      <select bind:value={shown}>{#each STYLES as [value, name]}<option {value}>{w(name)}</option>{/each}</select></label>
    <label class="field"><span>{w("font")}</span>
      <select disabled={!b.fonts} value={(shown === "body" ? b.fonts?.chosen : style.font) ?? ""} onchange={(e) => pickFont(e.currentTarget.value)}>
        {#if !b.fonts}<option value="">{w("findingFont")}</option>
        {:else if shown === "body"}<option value="">{b.fonts.closest ? w("fontLike", b.fonts.closest) : w("fontUnlike", USUAL_FONT)}</option>
        {:else}<option value="">{w("fontOfBook")}</option>{/if}
        {#each names as name}<option value={name}>{here(name) ? name : w("fontGone", name)}</option>{/each}
      </select></label>
    {@render number(w("textSize"), style.size, 8, 40, 1, (value) => (style.size = value))}
    {@render number(w("lineGap"), style.gap, 0.8, 2.4, 0.05, (value) => (style.gap = value))}
    {@render number(w("spaceAfter"), style.after, 0, 30, 1, (value) => (style.after = value))}
    <div class="field"><span>{w("alignment")}</span>
      <div class="tabs" role="group" aria-label={w("alignment")}>
        {#each ALIGNMENTS as [value, name, Icon]}
          <button aria-label={w(name)} title={w(name)} aria-pressed={style.align === value} onclick={() => set(() => (style.align = value))}><Icon /></button>
        {/each}
      </div></div>
    <div class="field"><span>{w("textColour")}</span><Colours label={w("textColour")} now={style.color} pick={(color) => set(() => (style.color = color))} /></div>
    <div class="row"><span>{w("bold")}</span><Switch on={style.bold} label={w("bold")} change={(on) => set(() => (style.bold = on))} /></div>
    <div class="row"><span>{w("italic")}</span><Switch on={style.italic} label={w("italic")} change={(on) => set(() => (style.italic = on))} /></div>
    <h2>{w("paper")}</h2>
    <div class="field"><span>{w("paperSize")}</span>
      <div class="tabs" role="group" aria-label={w("paperSize")}>
        {#each ["A4", "B5", "A5"] as size}<button aria-pressed={paper.size === size} onclick={() => set(() => (paper.size = size))}>{size}</button>{/each}
      </div></div>
    {@render number(w("margins"), paper.margin, 0.5, 4, 0.1, (value) => (paper.margin = value))}
    <div class="row"><span>{w("runningTitle")}</span><Switch on={paper.running} label={w("runningTitle")} change={(on) => set(() => (paper.running = on))} /></div>
    <div class="row"><span>{w("pageNumbers")}</span><Switch on={paper.numbers} label={w("pageNumbers")} change={(on) => set(() => (paper.numbers = on))} /></div>
    <div class="row"><span>{w("notesByPage")}</span><Switch on={paper.notes_by_page} label={w("notesByPage")} change={(on) => set(() => (paper.notes_by_page = on))} /></div>
    <button class="main" onclick={() => go("export")}><FileDown /><span>{w("exportBook")}</span></button>
  {/if}
</aside>
