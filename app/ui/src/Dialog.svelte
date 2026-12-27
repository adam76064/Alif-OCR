<script lang="ts">
  import X from "@lucide/svelte/icons/x";
  import type { Snippet } from "svelte";
  import { w } from "./app.svelte.ts";

  let { title, close, wide = false, children }: { title: string; close: () => void; wide?: boolean; children: Snippet } = $props();
  const id = $props.id();

  function open(panel: HTMLDialogElement) {
    panel.showModal();
    // The first thing to fill in, or else the first button.
    panel.querySelector<HTMLElement>("[data-first]")?.focus();
  }
</script>

<dialog class={{ wide }} aria-labelledby={id} onclose={close} {@attach open}>
  <header>
    <h2 {id}>{title}</h2>
    <button class="icon" onclick={close} aria-label={w("close")} title={w("close")}><X /></button>
  </header>
  {@render children()}
</dialog>
