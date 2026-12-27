<script lang="ts">
  // The block of the chosen line: its kind and look, its place in the order, and reading it again.
  import AlignCenter from "@lucide/svelte/icons/text-align-center";
  import AlignEnd from "@lucide/svelte/icons/text-align-end";
  import AlignStart from "@lucide/svelte/icons/text-align-start";
  import ArrowDown from "@lucide/svelte/icons/arrow-down";
  import ArrowUp from "@lucide/svelte/icons/arrow-up";
  import Bold from "@lucide/svelte/icons/bold";
  import Combine from "@lucide/svelte/icons/combine";
  import Plus from "@lucide/svelte/icons/plus";
  import Split from "@lucide/svelte/icons/split";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import type { Component } from "svelte";
  import { readers, w, type Reader } from "../app.svelte.ts";
  import { addTashkeel, areaOf, canSplitLine, changeBlock, changeKind, changeLine, changeTable, chosen, format, readArea, readable } from "./edit.ts";
  import Menu from "./Menu.svelte";
  import { inTable, isPicture } from "./spots.ts";
  import { blockOf, lineNow, linesOf, r } from "./state.svelte.ts";

  const KINDS = [["body", "kindBody"], ["heading", "heading"], ["verse", "kindVerse"], ["footnote", "footnote"], ["table", "table"], ["caption", "kindCaption"], ["header", "kindHeader"]];
  const TABLE = [["add_row", "addRow"], ["add_column", "addColumn"], ["remove_row", "removeRow"], ["remove_column", "removeColumn"], ["merge_next", "mergeNext"], ["merge_below", "mergeBelow"], ["split", "splitCells"]];

  const page = $derived(r.page!);
  const block = $derived(blockOf());
  const line = $derived(lineNow());
  const lines = $derived(block === null ? [] : linesOf(block));
  const place = $derived(lines.findIndex((l) => l.id === r.line));
  const first = $derived(page.lines.find((l) => l.id === chosen()[0]));
  // Kinds the list does not have are shown as text.
  const kind = $derived(line?.role === "page_number" ? "header" : KINDS.some(([k]) => k === line?.role) ? line!.role : "body");
  const isText = (b: number) => b >= 0 && b < page.blocks.length && linesOf(b).every((l) => !l.cell && !isPicture(l));

  /** Whether a change to the table can be made in this cell. */
  function able(change: string) {
    const { table, row, col, rows, cols } = line!.cell!;
    const shape = page.tables[table];
    if (change === "merge_next") return col + cols < shape.widths.length;
    if (change === "merge_below") return row + rows < shape.rows;
    return change !== "split" || rows * cols > 1;
  }
</script>

{#snippet tool(name: string, icon: Component, run: () => void, off = false)}
  {const Icon = $derived(icon)}
  <button class="icon" aria-label={w(name)} title={w(name)} disabled={off} onmousedown={(e) => e.preventDefault()} onclick={run}><Icon /></button>
{/snippet}
{#snippet toggle(name: string, icon: Component, on: boolean, run: () => void, title = w(name))}
  {const Icon = $derived(icon)}
  <button class="icon" aria-label={w(name)} {title} aria-pressed={on} onmousedown={(e) => e.preventDefault()} onclick={run}><Icon /></button>
{/snippet}

{#if block !== null && line}
  <div class="card">
    <h3>{r.chosen.length ? w("chosenLines", r.chosen.length) : w("block", block + 1)}</h3>
    {#if !isPicture(line)}
      <label class="field">{w("kind")}
        <select value={kind} onchange={(e) => { const role = e.currentTarget.value; e.currentTarget.value = kind; changeKind(role); }}>
          {#each KINDS as [value, name]}<option {value}>{w(name)}</option>{/each}
        </select>
      </label>
      <div class="mini" role="toolbar" aria-label={w("format")}>
        {@render toggle("bold", Bold, Boolean(first?.bold), () => format({ bold: !first?.bold }), `${w("bold")} (Ctrl B)`)}
        {#each [["start", "alignStart", AlignStart], ["center", "alignCenter", AlignCenter], ["end", "alignEnd", AlignEnd]] as const as [align, name, icon]}
          {@render toggle(name, icon, first?.align === align, () => format({ align: first?.align === align ? null : align }))}
        {/each}
      </div>
    {/if}
    <div class="mini" role="toolbar" aria-label={w("blockTools")}>
      {@render tool("moveUp", ArrowUp, () => changeBlock({ move: block - 1 }), block === 0)}
      {@render tool("moveDown", ArrowDown, () => changeBlock({ move: block + 2 }), block >= page.blocks.length - 1)}
      {@render tool("joinBlock", Combine, () => changeBlock("join"), !isText(block) || !isText(block + 1))}
      {@render tool("splitBlock", Split, () => changeBlock({ split: page.lines.indexOf(line) }), place < 1 || !isText(block) || line.role === "verse")}
      {@render tool("deleteBlock", Trash2, () => changeBlock("delete"))}
    </div>
    {#if inTable(line)}
      <div class="mini words" role="toolbar" aria-label={w("table")}>
        {#each TABLE as [change, name]}<button disabled={!able(change)} onmousedown={(e) => e.preventDefault()} onclick={() => changeTable(change)}>{w(name)}</button>{/each}
      </div>
    {/if}
    {#if !isPicture(line)}
      <Menu label={w("readBlock")} disabled={!readable()} options={readers()} pick={(reader) => readArea(reader as Reader, areaOf(block), block)} />
      <button disabled={r.busy} onclick={() => addTashkeel("paragraph")}>{w("addTashkeel")}</button>
      <h3>{w("lineOf", place + 1, lines.length)}</h3>
      <div class="mini" role="toolbar" aria-label={w("lineTools")}>
        {@render tool("addLine", Plus, () => changeLine("add"))}
        {@render tool("joinLine", Combine, () => changeLine("join"), place >= lines.length - 1 || Boolean(line.cell && lines[place + 1].cell?.col !== line.cell.col))}
        {@render tool("splitLine", Split, () => changeLine({ split: r.word }), !canSplitLine())}
        {@render tool("deleteLine", Trash2, () => changeLine("delete"))}
      </div>
    {/if}
  </div>
{/if}
