<script lang="ts">
  // A picture that was copied from Google's results, beside the one on the page.
  import { w } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import Crop from "./Crop.svelte";
  import { pastePicture } from "./edit.ts";
  import { copiedPicture, r, type Copied } from "./state.svelte.ts";

  let { line, copied }: { line: number; copied: Copied } = $props();
  const box = $derived(r.page?.lines.find((l) => l.id === line)?.bbox);
  const size = (a: number, b: number) => w("size", Math.round(a), Math.round(b));
  const close = () => (r.panel = null);
  async function use() {
    await pastePicture(line, copied.mark);
    close();
  }
</script>

<Dialog title={w("copiedTitle")} {close} wide>
  {#if box}
    <div class="compared">
      <figure><Crop {box} width={100} /><figcaption>{w("copiedPage", size(box.x1 - box.x0, box.y1 - box.y0))}</figcaption></figure>
      <figure><img src={copiedPicture(copied.mark)} alt=""><figcaption>{w("copiedNew", size(copied.width, copied.height))}</figcaption></figure>
    </div>
  {/if}
  <footer>
    <button class="main" data-first onclick={use}>{w("copiedUse")}</button>
    <button onclick={close}>{w("cancel")}</button>
  </footer>
</Dialog>
