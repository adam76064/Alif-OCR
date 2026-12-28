<script lang="ts">
  // How a book is shared: who can reach it, and what this person is called.
  import Cloud from "@lucide/svelte/icons/cloud";
  import Globe from "@lucide/svelte/icons/globe";
  import Wifi from "@lucide/svelte/icons/wifi";
  import { invoke } from "@tauri-apps/api/core";
  import { app, change, guard, w, watch } from "../app.svelte.ts";
  import { saveTyping } from "../review/state.svelte.ts";
  import { refreshTeam } from "./team.svelte.ts";

  const WAYS = [["near", Wifi], ["online", Globe], ["cloud", Cloud]] as const;
  let at = $state<(typeof WAYS)[number][0]>("near");
  let name = $state(app.settings.name);
  let reviews = $state(1);
  let busy = $state(false);
  /** The address of this person's own service, once it is set up. */
  let service = $state<string | null>(null);
  let token = $state("");

  const find = async () => void (service = await invoke<string | null>("cloud_service"));
  watch(find)();
  const wait = (work: () => Promise<unknown>) => guard(async () => {
    busy = true;
    try {
      await work();
    } finally {
      busy = false;
    }
  });
  const setUp = wait(async () => {
    try {
      await invoke("set_up_cloud", { token: token.trim() });
      token = "";
    } finally {
      // It can be there although it does not answer yet.
      await find();
    }
  });
  const removeService = wait(async () => {
    await invoke("remove_cloud");
    service = null;
  });
  const share = wait(async () => {
    await saveTyping();
    await change({ name: name.trim() });
    await invoke("share_book", { name: name.trim(), at, reviews });
    await refreshTeam();
  });
</script>

<form onsubmit={(e) => { e.preventDefault(); share(); }}>
  <p>{w("shareMore")}</p>
  <div class="profiles sharing" role="radiogroup" aria-label={w("shareWho")}>
    {#each WAYS as [id, Icon]}
      <button type="button" role="radio" aria-checked={at === id} onclick={() => (at = id)}><Icon /><strong>{w(`share_${id}`)}</strong><span class="soft">{w(`shareMore_${id}`)}</span></button>
    {/each}
  </div>
  {#if at === "near"}<p class="soft">{w("shareNearHow")}</p>{/if}
  {#if at === "online"}<p class="soft">{w("shareOnlineHow")}</p>{/if}
  {#if at === "cloud"}
    <p class="soft">{w("cloudHow")}</p>
    {#if service}
      <div class="row"><div><strong>{w("cloudReady")}</strong><span class="soft"><bdi>{service}</bdi></span></div><button type="button" disabled={busy} onclick={removeService}>{w("cloudForget")}</button></div>
    {:else}
      <ol class="how">
        <li>{w("cloudStep1")} <button type="button" onclick={guard(() => invoke("open_cloud_page"))}>{w("cloudOpen")}</button></li>
        <li>{w("cloudStep2")}
          <div class="key"><input type="password" dir="ltr" autocomplete="off" aria-label={w("cloudToken")} placeholder={w("cloudToken")} bind:value={token}><button type="button" disabled={busy || !token.trim()} onclick={setUp}>{w(busy ? "cloudBusy" : "cloudSet")}</button></div></li>
      </ol>
    {/if}
  {/if}
  <div class="two">
    <label class="field">{w("yourName")}<input data-first maxlength="60" dir="auto" bind:value={name}></label>
    <div class="field">{w("teamReviews")}
      <div class="tabs" role="group" aria-label={w("teamReviews")}>
        {#each [[1, "one"], [2, "two"]] as const as [n, label]}<button type="button" aria-pressed={reviews === n} onclick={() => (reviews = n)}>{w(label)}</button>{/each}
      </div></div>
  </div>
  <footer><button class="main" disabled={busy || !name.trim() || (at === "cloud" && !service)}>{w(busy ? "sharing" : "shareYes")}</button></footer>
</form>
