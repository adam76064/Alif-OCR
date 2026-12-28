<script lang="ts">
  import Check from "@lucide/svelte/icons/check";
  import Download from "@lucide/svelte/icons/download";
  import WandSparkles from "@lucide/svelte/icons/wand-sparkles";
  import { invoke } from "@tauri-apps/api/core";
  import { app, change, guard, w } from "./app.svelte.ts";
  import { setUpAi } from "./consent.js";
  import { asked, fetchModel, model, waiting } from "./describe.svelte.ts";
  import Dialog from "./Dialog.svelte";
  import { DESCRIBERS } from "./options.ts";
  import Switch from "./Switch.svelte";

  const { picture, now, left = 0, answer } = asked.now!;
  const kept = waiting.get(picture);
  let text = $state(kept ?? now?.text ?? "");
  let decoration = $state(now?.decoration ?? false);
  /** Whether the text has words that nobody has accepted yet. */
  let unchecked = $state(kept !== undefined);
  let step = $state<"write" | "get" | "send" | "busy">("write");
  let size = $state(0);
  let open = true;
  // A description can be taken away again, but an empty one is no answer to a question.
  const nothing = $derived(!decoration && !text.trim());
  const who = $derived(app.settings.describer);

  const save = () => {
    waiting.delete(picture);
    open = false;
    answer({ description: nothing ? null : { text: decoration ? "" : text.trim(), decoration } });
  };
  /** Closes without saving. A suggestion is shown again the next time. */
  const leave = (how: "later" | null) => {
    if (unchecked && text.trim()) waiting.set(picture, text);
    else waiting.delete(picture);
    open = false;
    answer(how);
  };

  const suggest = guard(async () => {
    if (who === "ai") {
      const { has_key, service } = await invoke<{ has_key: boolean; service: string }>("ai");
      if (!has_key && service !== "other" && !(await setUpAi())) return;
      if (!model.maySend) return void (step = "send");
    } else {
      step = "busy";
      size = await invoke<number>("to_fetch").finally(() => (step = "write"));
      if (size) return void (step = "get");
    }
    await look();
  });
  const look = guard(async () => {
    step = "busy";
    try {
      const said = await invoke<string>("suggest", { picture: decodeURIComponent(new URL(picture).pathname.slice(1)) });
      // What the person wrote stays, and an earlier suggestion does not.
      const own = unchecked ? "" : text.trim();
      const both = own ? `${own} ${said}` : said;
      if (!open) return void waiting.set(picture, both);
      [text, unchecked] = [both, true];
    } finally {
      step = "write";
    }
  });
  const get = guard(async () => {
    step = "write";
    await fetchModel(who);
    if (open) await look();
  });
  const send = () => {
    model.maySend = true;
    look();
  };
</script>

<Dialog title={w("describeTitle")} close={() => open && leave(null)} wide>
  <form class="describe" onsubmit={(e) => (e.preventDefault(), save())}>
    <img src={picture} alt={w("picture")}>
    <div>
      <label class="field"><span>{w("describeWhat")}</span>
        <textarea rows="4" dir="auto" lang={app.settings.language} data-first disabled={decoration} readonly={step === "busy"} placeholder={w("describeHint")} bind:value={text}></textarea></label>
      {#if unchecked && !decoration}<p class="hard" role="status"><span>{w("unchecked")}</span></p>{/if}
      {#if !decoration}
        <div class="suggest">
          {#if model.coming !== null}
            <p role="status">{w("suggestGetting", model.coming)}</p>
            <progress max="100" value={model.coming} aria-label={w("download")}></progress>
          {:else if step === "get" || step === "send"}
            <p>{step === "get" ? w("suggestGet", w("megabytes", Math.round(size / 1e6))) : w("suggestSend")}</p>
            <div>
              {#if step === "get"}<button type="button" class="main" onclick={get}><Download /><span>{w("download")}</span></button>
              {:else}<button type="button" class="main" onclick={send}>{w("suggestSendYes")}</button>{/if}
              <button type="button" onclick={() => (step = "write")}>{w("notNow")}</button>
            </div>
          {:else}
            <div>
              <button type="button" disabled={step === "busy"} onclick={suggest}><WandSparkles /><span>{w(step === "busy" ? "suggesting" : "suggest")}</span></button>
              <select aria-label={w("suggestedBy")} disabled={step === "busy"} value={who} onchange={(e) => change({ describer: e.currentTarget.value as typeof who })}>
                {#each DESCRIBERS as [value, name]}<option {value}>{w(name)}</option>{/each}
              </select>
            </div>
            <p class="soft">{w(`${who}Note`)}</p>
          {/if}
        </div>
      {/if}
      <div class="row"><div><strong>{w("decoration")}</strong><span class="soft">{w("decorationMore")}</span></div>
        <Switch on={decoration} label={w("decoration")} change={(on) => (decoration = on)} /></div>
    </div>
    <footer>
      <button class="main" disabled={(nothing && !now) || step === "busy"}><Check /><span>{w(unchecked && !decoration ? "acceptAndSave" : "keep")}</span></button>
      {#if unchecked && !decoration}<button type="button" onclick={() => leave("later")}>{w("decideLater")}</button>
      {:else}<button type="button" onclick={() => leave(null)}>{w("cancel")}</button>{/if}
      {#if left}<span class="gap"></span><span class="soft">{w("describeLeft", left)}</span>{/if}
    </footer>
  </form>
</Dialog>
