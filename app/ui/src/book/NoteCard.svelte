<script lang="ts">
  // The text of the chosen footnote, in a small editor of its own. What is written there goes into the book at once.
  import X from "@lucide/svelte/icons/x";
  import { baseKeymap } from "prosemirror-commands";
  import { keymap } from "prosemirror-keymap";
  import type { Node } from "prosemirror-model";
  import { EditorState, TextSelection } from "prosemirror-state";
  import { StepMap } from "prosemirror-transform";
  import { EditorView } from "prosemirror-view";
  import { w } from "../app.svelte.ts";
  import { addBreak, mark } from "./commands.ts";
  import { redoText, undoText } from "./editor.ts";
  import { countNotes } from "./numbers.ts";
  import { b, editor } from "./state.svelte.ts";

  let place = $state<HTMLElement>();
  let inner: EditorView | null = null;
  let sign = $state("");

  /** Back to the text, right after the mark. */
  function leave() {
    const { view } = editor;
    if (!view || b.here?.note == null) return;
    const node = view.state.doc.nodeAt(b.here.note)!;
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, b.here.note + node.nodeSize)));
    view.focus();
  }

  function begin(node: Node) {
    const outer = editor.view!;
    const does = (work: () => void) => () => (work(), true);
    inner = new EditorView(place!, {
      state: EditorState.create({
        doc: node,
        plugins: [
          keymap({ "Mod-z": does(undoText), "Mod-y": does(redoText), "Shift-Mod-z": does(redoText), "Mod-b": mark("bold"), "Mod-i": mark("italic"), "Mod-u": mark("underline"), Enter: addBreak, Escape: does(leave) }),
          keymap(baseKeymap),
        ],
      }),
      attributes: { role: "textbox", "aria-label": w("noteText"), dir: "auto" },
      dispatchTransaction(tr) {
        const { state, transactions } = inner!.state.applyTransaction(tr);
        inner!.updateState(state);
        if (tr.getMeta("outside") || b.here?.note == null) return;
        // The same steps, at the place of the note in the book.
        const change = outer.state.tr;
        const shift = StepMap.offset(b.here.note + 1);
        for (const { steps } of transactions) for (const step of steps) change.step(step.map(shift)!);
        if (change.docChanged) outer.dispatch(change);
      },
    });
    inner.focus();
  }

  /** Follows what became of the note in the book, as when something is taken back. */
  function follow(node: Node) {
    const start = node.content.findDiffStart(inner!.state.doc.content);
    if (start === null) return;
    let { a, b: end } = node.content.findDiffEnd(inner!.state.doc.content)!;
    const overlap = start - Math.min(a, end);
    if (overlap > 0) [a, end] = [a + overlap, end + overlap];
    inner!.dispatch(inner!.state.tr.replace(start, end, node.slice(start, a)).setMeta("outside", true));
  }

  const at = $derived(b.here?.note ?? null);
  $effect(() => {
    if (at === null || !place) return;
    begin(editor.view!.state.doc.nodeAt(at)!);
    return () => {
      inner?.destroy();
      inner = null;
    };
  });
  $effect(() => {
    if (!b.here || at === null || !editor.view) return;
    const { doc } = editor.view.state;
    const node = doc.nodeAt(at);
    if (inner && node) follow(node);
    sign = countNotes(doc, b.look?.paper.notes_by_page ?? true).find(({ pos }) => pos === at)?.sign ?? "";
  });
</script>

{#if at !== null}
  <aside id="note" aria-label={w("styleNote")}>
    <strong><bdi>{sign}</bdi></strong>
    <div class="paper" bind:this={place}></div>
    <button class="icon" aria-label={w("close")} title="{w('close')} (Esc)" onclick={leave}><X /></button>
  </aside>
{/if}
