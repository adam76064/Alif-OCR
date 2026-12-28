<script lang="ts">
  // One line of text to correct, with the words in doubt coloured behind it.
  import { guard, w } from "../app.svelte.ts";
  import { rightBlock, stepBlock } from "./blocks.ts";
  import { toNextDoubt } from "./checks.ts";
  import { chooseTo, chosen } from "./edit.ts";
  import { inTable, type Line } from "./spots.ts";
  import { r, saveLine, saveTyping, spots, type, wide } from "./state.svelte.ts";
  import { closed } from "../team/team.svelte.ts";
  import { choices, choose, keepWord } from "./words.ts";

  let { line, n }: { line: Line; n: number } = $props();

  const words = $derived(spots(line));
  const doubts = $derived(words.filter((s) => s.doubt));
  // A number in a table stands where the words of its column stand.
  const dir = $derived(inTable(line) && !/\p{L}/u.test(line.text) ? undefined : "auto");
  const now = $derived(line.id === r.line);
  const offered = $derived(now && r.word !== null && words[r.word]?.doubt ? words[r.word] : null);
  const said = $derived.by(() => {
    const parts = [w("line", n)];
    if (["heading", "footnote", "header", "page_number", "verse", "table"].includes(line.role)) parts.push(w(line.role));
    if (line.reviewed) parts.push(w("reviewed"));
    else if (doubts.length) parts.push(`${w("check")}: ${doubts.map((s) => s.text).join(" ")}`);
    return parts.join(w("comma"));
  });

  function input(e: Event & { currentTarget: HTMLTextAreaElement }) {
    const field = e.currentTarget;
    if (field.value.includes("\n")) field.value = field.value.replace(/\s*\n\s*/g, " ");
    type(line.id, field.value);
  }

  // Enter accepts the line and goes to the next one; the arrows move without accepting.
  function keys(e: KeyboardEvent & { currentTarget: HTMLTextAreaElement }) {
    const fields = [...document.querySelectorAll<HTMLTextAreaElement>("#middle textarea[data-line]")];
    const at = fields.indexOf(e.currentTarget);
    const beside = (step: 1 | -1) => (fields[at + step] ? fields[at + step].focus() : r.view === "blocks" && stepBlock(step));
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      if (r.view === "blocks" && (e.ctrlKey || e.metaKey)) return void rightBlock();
      if (closed()) return void beside(1);
      const accept = guard(saveLine)(line.id, e.currentTarget.value);
      if (e.ctrlKey || e.metaKey) accept.then(guard(toNextDoubt));
      else beside(1);
    } else if (e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      const next = fields[at + step];
      if (!next && !e.shiftKey) return void beside(step);
      if (next && e.shiftKey) chooseTo(Number(next.dataset.line));
      const more = r.chosen;
      next?.focus();
      if (e.shiftKey) r.chosen = more;
    }
  }

  function focus() {
    if (r.line === line.id) return;
    r.line = line.id;
    r.word = null;
    r.chosen = [];
  }

  // Shift adds everything from the line before to this one.
  function press(e: MouseEvent) {
    // The menu says itself what it is about.
    if (e.button) return e.preventDefault();
    if (!e.shiftKey || r.line === null || r.line === line.id) return void (r.chosen = []);
    e.preventDefault();
    chooseTo(line.id);
  }
</script>

<div class={["line", { bold: line.bold, reviewed: line.reviewed, chosen: r.chosen.length > 0 && chosen().includes(line.id) }]} title={line.reviewed ? w("reviewed") : undefined}
  style:text-align={line.align}>
  <div class="back" {dir} aria-hidden="true">{#each words as s, k}{line.text.slice(k ? words[k - 1].end : 0, s.start)}<span class={{ doubt: s.doubt, now: now && k === r.word }}>{s.text}</span>{/each}{line.text.slice(words.at(-1)?.end ?? 0)}&#8203;</div>
  <textarea {dir} rows="1" readonly={Boolean(closed())} spellcheck="false" data-line={line.id} aria-label={said} value={line.text}
    oninput={input} onkeydown={keys} onmousedown={press} onblur={guard(saveTyping)}
    onfocus={focus}></textarea>
  {#if offered && !wide.current && !r.open}
    <div class="offer" role="toolbar" aria-label={w("choices")}>
      {#each choices() as other, i}
        <!-- The cursor stays in the text. -->
        <button class="word" title="Alt+{i + 1}" onmousedown={(e) => e.preventDefault()} onclick={() => choose(i + 1)}>{other}</button>
      {/each}
      <button title="Alt+0" onmousedown={(e) => e.preventDefault()} onclick={() => keepWord()}>{w("asRead")}</button>
    </div>
  {/if}
</div>
