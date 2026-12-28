<script lang="ts">
  import Check from "@lucide/svelte/icons/check";
  import { app, w } from "./app.svelte.ts";
  import { asked } from "./describe.svelte.ts";
  import Dialog from "./Dialog.svelte";
  import Switch from "./Switch.svelte";

  const { picture, now, left = 0, answer } = asked.now!;
  let text = $state(now?.text ?? "");
  let decoration = $state(now?.decoration ?? false);
  // A description can be taken away again, but an empty one is no answer to a question.
  const nothing = $derived(!decoration && !text.trim());

  const save = () => answer({ description: nothing ? null : { text: decoration ? "" : text.trim(), decoration } });
</script>

<Dialog title={w("describeTitle")} close={() => answer(null)} wide>
  <form class="describe" onsubmit={(e) => (e.preventDefault(), save())}>
    <img src={picture} alt={w("picture")}>
    <div>
      <label class="field"><span>{w("describeWhat")}</span>
        <textarea rows="4" dir="auto" lang={app.settings.language} data-first disabled={decoration} placeholder={w("describeHint")} bind:value={text}></textarea></label>
      <div class="row"><div><strong>{w("decoration")}</strong><span class="soft">{w("decorationMore")}</span></div>
        <Switch on={decoration} label={w("decoration")} change={(on) => (decoration = on)} /></div>
    </div>
    <footer>
      <button class="main" disabled={nothing && !now}><Check /><span>{w("keep")}</span></button>
      <button type="button" onclick={() => answer(null)}>{w("cancel")}</button>
      {#if left}<span class="gap"></span><span class="soft">{w("describeLeft", left)}</span>{/if}
    </footer>
  </form>
</Dialog>
