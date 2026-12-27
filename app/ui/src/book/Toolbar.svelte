<script lang="ts">
  import AlignCenter from "@lucide/svelte/icons/text-align-center";
  import AlignEnd from "@lucide/svelte/icons/text-align-end";
  import AlignJustify from "@lucide/svelte/icons/text-align-justify";
  import AlignStart from "@lucide/svelte/icons/text-align-start";
  import Bold from "@lucide/svelte/icons/bold";
  import Italic from "@lucide/svelte/icons/italic";
  import ListIcon from "@lucide/svelte/icons/list";
  import ListOrdered from "@lucide/svelte/icons/list-ordered";
  import RemoveFormatting from "@lucide/svelte/icons/remove-formatting";
  import SeparatorHorizontal from "@lucide/svelte/icons/separator-horizontal";
  import Superscript from "@lucide/svelte/icons/superscript";
  import TableIcon from "@lucide/svelte/icons/table";
  import Underline from "@lucide/svelte/icons/underline";
  import type { Component } from "svelte";
  import type { Command } from "prosemirror-state";
  import { addColumnAfter, addRowAfter, deleteColumn, deleteRow, deleteTable, mergeCells, splitCell } from "prosemirror-tables";
  import { w } from "../app.svelte.ts";
  import Menu from "../review/Menu.svelte";
  import Colours from "./Colours.svelte";
  import { addNote, addPageBreak, addTable, mark, plainWords, setAlign, setList, setMark, setStyle, setWidth } from "./commands.ts";
  import { can, run } from "./editor.ts";
  import { STYLES } from "./schema.ts";
  import { b, USUAL_FONT } from "./state.svelte.ts";

  const SIZES = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 28, 32, 36, 48];
  const here = $derived(b.here);
  const names = $derived([...new Set([USUAL_FONT, ...(b.fonts?.names ?? [])])].sort((x, y) => x.localeCompare(y)));
  const tableWork: Record<string, Command> = {
    row: addRowAfter, column: addColumnAfter, rowGone: deleteRow, columnGone: deleteColumn, merge: mergeCells, split: splitCell, gone: deleteTable,
  };
  const tableNames = $derived([
    ["row", w("addRow")], ["column", w("addColumn")], ["rowGone", w("removeRow")], ["columnGone", w("removeColumn")],
    ["merge", w("mergeCells")], ["split", w("splitCell")], ["gone", w("removeTable")],
  ] as [string, string][]);
</script>

{#snippet tool(Icon: Component, name: string, command: Command, keys = "", on?: boolean)}
  <!-- The text keeps its cursor while a button is pressed. -->
  <button class="icon" aria-label={name} title={keys ? `${name} (${keys})` : name} aria-pressed={on} disabled={!can(command)} onmousedown={(e) => e.preventDefault()} onclick={() => run(command)}><Icon /></button>
{/snippet}

<select aria-label={w("paragraphStyle")} title={w("paragraphStyle")} value={here?.style ?? ""} disabled={!here?.style} onchange={(e) => run(setStyle(e.currentTarget.value))}>
  {#each STYLES as [style, name]}<option value={style}>{w(name)}</option>{/each}
</select>
<select class="font" aria-label={w("font")} title={w("font")} value={here?.marks.font ?? ""} onchange={(e) => run(setMark("font", e.currentTarget.value || null))}>
  <option value="">{w("fontOfStyle")}</option>
  {#each names as name}<option>{name}</option>{/each}
</select>
<select aria-label={w("textSize")} title={w("textSize")} value={String(here?.marks.size ?? "")} onchange={(e) => run(setMark("size", Number(e.currentTarget.value) || null))}>
  <option value="">{w("sizeOfStyle")}</option>
  {#each SIZES as size}<option value={String(size)}>{size}</option>{/each}
</select>
<span class="group">
  {@render tool(Bold, w("bold"), mark("bold"), "Ctrl B", !!here?.marks.bold)}
  {@render tool(Italic, w("italic"), mark("italic"), "Ctrl I", !!here?.marks.italic)}
  {@render tool(Underline, w("underline"), mark("underline"), "Ctrl U", !!here?.marks.underline)}
  {@render tool(RemoveFormatting, w("plainWords"), plainWords)}
</span>
<Colours label={w("textColour")} now={here?.marks.color ?? null} pick={(color) => run(setMark("color", color))} />
<span class="group">
  {@render tool(AlignStart, w("alignStart"), setAlign("start"), "", here?.align === "start")}
  {@render tool(AlignCenter, w("alignCenter"), setAlign("center"), "", here?.align === "center")}
  {@render tool(AlignEnd, w("alignEnd"), setAlign("end"), "", here?.align === "end")}
  {@render tool(AlignJustify, w("alignJustify"), setAlign("justify"), "", here?.align === "justify")}
</span>
<span class="group">
  {@render tool(ListIcon, w("bulletList"), setList("bullet"), "", here?.list === "bullet")}
  {@render tool(ListOrdered, w("numberList"), setList("number"), "", here?.list === "number")}
</span>
<span class="group">
  {@render tool(Superscript, w("addNote"), addNote, "Ctrl Alt F")}
  {@render tool(SeparatorHorizontal, w("addPageBreak"), addPageBreak, "Ctrl Enter")}
  {#if here?.table}
    <Menu label={w("table")} options={tableNames} pick={(what) => run(tableWork[what])} icon={TableIcon} />
  {:else}
    {@render tool(TableIcon, w("addTable"), addTable())}
  {/if}
</span>
{#if here?.picture}
  {const { pos, width } = $derived(here.picture)}
  <label class="with">{w("pictureWidth")}
    <input type="range" min="5" max="100" value={Math.round(width * 100)} onchange={(e) => run(setWidth(pos, Number(e.currentTarget.value) / 100))}>
  </label>
{/if}
