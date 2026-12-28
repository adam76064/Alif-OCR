<script lang="ts">
  // Beside the text: the chosen word and block, and what there is to look at in the whole book.
  import BookIcon from "@lucide/svelte/icons/book";
  import Check from "@lucide/svelte/icons/check";
  import Feather from "@lucide/svelte/icons/feather";
  import Quote from "@lucide/svelte/icons/quote";
  import SpellCheck from "@lucide/svelte/icons/spell-check";
  import Superscript from "@lucide/svelte/icons/superscript";
  import Table from "@lucide/svelte/icons/table";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { app, w } from "../app.svelte.ts";
  import BlockCard from "./BlockCard.svelte";
  import { doubtsLeft, findings, hunt, KINDS, nextDoubt } from "./checks.ts";
  import { isTaken } from "../team/team.svelte.ts";
  import { r } from "./state.svelte.ts";
  import WordCard from "./WordCard.svelte";

  const ICONS = { verse: BookIcon, hadith: Quote, poem: Feather, table: Table, note: Superscript, hard: TriangleAlert };
  const all = $derived(r.book!.pages.filter((p) => !isTaken(p.id)).flatMap(findings));
  const rows = $derived([
    { name: "words", icon: SpellCheck, left: doubtsLeft(), go: () => nextDoubt() },
    ...KINDS.filter((k) => k !== "hadith" || app.settings.hadiths).map((kind) => ({
      name: kind, icon: ICONS[kind], left: all.filter((f) => f.kind === kind).length, go: () => hunt(kind),
    })),
  ]);
</script>

<aside id="check" aria-label={w("toCheckHere")}>
  {#if r.view !== "words"}
    <WordCard />
    <BlockCard />
  {/if}
  <h3>{w("toCheckInBook")}</h3>
  <ul class="checks">
    {#each rows as { name, icon, left, go } (name)}
      {const Icon = $derived(left ? icon : Check)}
      <li><button disabled={!left} onclick={go}><Icon /><span>{w(`check_${name}`)}</span><b>{left}</b></button></li>
    {/each}
  </ul>
</aside>
