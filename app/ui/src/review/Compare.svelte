<script lang="ts">
  // Reads the page with another reader and shows the lines that differ, to pick the better ones.
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { problem, w, type Reader } from "../app.svelte.ts";
  import { agreeTo } from "../consent.js";
  import Dialog from "../Dialog.svelte";
  import { findings, lookAgain } from "./checks.ts";
  import Crop from "./Crop.svelte";
  import type { Box } from "./spots.ts";
  import { info, inTurn, r, reload, saveTyping } from "./state.svelte.ts";

  let { reader }: { reader: Reader } = $props();
  type Other = { line: number | null; bbox: Box; text: string };
  let rows = $state.raw<Other[] | null>(null);
  let taken = $state<boolean[]>([]);

  const close = () => (r.panel = null);
  const name = (of: Reader) => w({ offline: "builtIn", screen_ai: "screenAi", lens: "lens", ai: "aiReader" }[of]);
  const own = $derived.by((): Reader => {
    const engine = info()?.engine;
    return engine === "waraqa-v1" ? "offline" : engine === "google-lens" ? "lens" : engine === "screen-ai" ? "screen_ai" : "ai";
  });
  const lineOf = (id: number | null) => r.page?.lines.find((l) => l.id === id);

  onMount(async () => {
    try {
      await saveTyping();
      if (!(await agreeTo(reader, () => 1))) return close();
      const found = await invoke<Other[]>("compare", { id: r.page!.id, reader });
      // What the person wrote stays unless they say otherwise.
      taken = found.map((f) => !lineOf(f.line)?.reviewed);
      rows = found;
    } catch (e) {
      close();
      problem(e);
    }
  });

  const take = inTurn(async () => {
    const { id } = r.page!;
    const lines = $state.snapshot(rows!.filter((_, i) => taken[i]));
    // First this, so that Undo takes back the lines first.
    if (findings(info()!).some((f) => f.name === "hard")) await invoke("settle_finding", { id, name: "hard" });
    if (lines.length) await invoke("take", { id, lines });
    close();
    await reload([id]);
    lookAgain([id]);
  });
</script>

<Dialog title={w("compare")} {close} wide>
  {#if !rows}
    <p role="status">{w("readingWith", name(reader))}</p>
    <progress aria-label={w("readingWith", name(reader))}></progress>
  {:else if !rows.length}
    <p>{w("readersAgree")}</p>
    <footer><button class="main" onclick={close}>{w("close")}</button></footer>
  {:else}
    <p class="soft">{w("compareMore")}</p>
    {#each rows as row, i}
      <fieldset class="versus">
        <legend class="hidden">{w("line", i + 1)}</legend>
        <Crop box={row.bbox} />
        {#each [[false, name(own), lineOf(row.line)?.text], [true, name(reader), row.text]] as const as [other, reads, text]}
          <label>
            <input type="radio" name="line-{i}" checked={taken[i] === other} onchange={() => (taken[i] = other)}>
            <span class="soft">{reads}</span><span class="naskh" dir="auto">{text ?? w("noLine")}</span>
          </label>
        {/each}
      </fieldset>
    {/each}
    <footer>
      <button class="main" onclick={take}>{w("useThese")}</button>
      <button onclick={close}>{w("cancel")}</button>
    </footer>
  {/if}
</Dialog>
