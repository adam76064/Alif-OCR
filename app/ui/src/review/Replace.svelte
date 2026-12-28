<script lang="ts">
  // Finds text in the whole book, and puts another in its place.
  import { invoke } from "@tauri-apps/api/core";
  import { toast, w, watch } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import { lookAgain } from "./checks.ts";
  import { undo } from "./edit.ts";
  import { goTo, inTurn, r, reload, saveTyping, show, spots, type Place } from "./state.svelte.ts";

  const SHOWN = 200;
  let search = $state({ text: "", marks: true, forms: false, whole: false });
  let to = $state("");
  let found = $state.raw<Place[]>([]);
  let asked = 0;

  const look = watch(async () => {
    const mine = ++asked;
    await saveTyping();
    const now = search.text.trim() ? await invoke<Place[]>("find", { search: $state.snapshot(search) }) : [];
    if (mine === asked) found = now;
  });
  $effect(() => {
    void Object.values(search);
    const timer = setTimeout(look, 200);
    return () => clearTimeout(timer);
  });

  const page = (id: number) => (r.book?.pages.findIndex((p) => p.id === id) ?? 0) + 1;
  const close = () => (r.panel = null);

  const replace = inTurn(async (places: Place[]) => {
    const left = await invoke<number>("replace", { search: $state.snapshot(search), places: places.map(({ page, line, nth }) => ({ page, line, nth })), to });
    await reload();
    lookAgain([...new Set(places.map((p) => p.page))]);
    toast(left ? w("teamLeft", left) : w("placesChanged", places.length), undo);
    if (places.length === found.length) close();
    else await look();
  });

  const go = inTurn(async ({ page, line, before, here }: Place) => {
    close();
    if (r.view === "words") r.view = "side";
    await show(page);
    const there = r.page!.lines.find((l) => l.id === line);
    const word = there ? spots(there).findIndex((s) => s.end > before.length && s.start < before.length + here.length) : -1;
    if (there) await goTo(line, word < 0 ? null : word);
  });
</script>

<Dialog title={w("replace")} {close} wide>
  <div class="two">
    <label class="field">{w("findText")}<input data-first class="naskh" dir="auto" spellcheck="false" autocomplete="off" bind:value={search.text}></label>
    <label class="field">{w("replaceWith")}<input class="naskh" dir="auto" spellcheck="false" autocomplete="off" bind:value={to}></label>
  </div>
  <div class="ways">
    <label class="check"><input type="checkbox" bind:checked={search.marks}><span>{w("ignoreMarks")}</span></label>
    <label class="check"><input type="checkbox" bind:checked={search.forms}><span>{w("sameForms")}</span></label>
    <label class="check"><input type="checkbox" bind:checked={search.whole}><span>{w("wholeWords")}</span></label>
  </div>
  <p class="soft" role="status">{search.text.trim() ? w("found", found.length) : ""}</p>
  <ul class="places">
    {#each found.slice(0, SHOWN) as place}
      <li>
        <button class="naskh" dir="auto" title={w("showIt")} onclick={() => go(place)}>{place.before.slice(-40)}<mark>{place.here}</mark>{place.after.slice(0, 40)}</button>
        <span class="soft">{w("page", page(place.page))}</span>
        <button onclick={() => replace([place])}>{w("replaceOne")}</button>
      </li>
    {/each}
    {#if found.length > SHOWN}<li class="soft">{w("andMore", found.length - SHOWN)}</li>{/if}
  </ul>
  <footer>
    <button class="main" disabled={!found.length} onclick={() => replace(found)}>{to ? w("replaceAll", found.length) : w("removeAll", found.length)}</button>
    <button onclick={close}>{w("close")}</button>
  </footer>
</Dialog>
