<script lang="ts">
  // Goes around the window: a light on one part after the other, and what it is for.
  import { onMount } from "svelte";
  import { app, w } from "./app.svelte.ts";

  const STEPS = [
    ["#drop", "library"],
    ["#rail [data-to=pages]", "pages"],
    ["#rail [data-to=review]", "review"],
    ["#rail [data-to=book]", "book"],
    ["#rail [data-to=export]", "export"],
    ["#rail [data-to=settings]", "settings"],
    ["#finder", "findAction"],
    ["#help", "helpTitle"],
  ] as const;

  let at = $state(0);
  let panel: HTMLDialogElement;
  let light = $state({ x: 0, y: 0, w: 0, h: 0 });
  let place = $state({ x: 0, y: 0 });
  const [, name] = $derived(STEPS[at]);

  /** Puts the light on the part, and the words where there is room beside it. */
  function show() {
    const part = document.querySelector(STEPS[at][0]);
    if (!part) return;
    const r = part.getBoundingClientRect();
    light = { x: r.x - 5, y: r.y - 5, w: r.width + 10, h: r.height + 10 };
    const { offsetWidth: width, offsetHeight: height } = panel;
    const fit = (v: number, size: number, all: number) => Math.max(10, Math.min(v, all - size - 10));
    const beside = r.width < innerWidth / 3 && r.height < innerHeight / 3 && innerWidth > 800 && r.y > 80;
    const x = beside ? (r.x > innerWidth / 2 ? r.x - width - 18 : r.right + 18) : r.x + r.width / 2 - width / 2;
    const y = beside ? r.y : r.bottom + height + 30 < innerHeight ? r.bottom + 18 : r.y - height - 18;
    place = { x: fit(x, width, innerWidth), y: fit(y, height, innerHeight) };
  }

  function go(step: number) {
    at = Math.max(0, Math.min(STEPS.length - 1, at + step));
  }
  function keys(e: KeyboardEvent) {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (step) go(app.settings.language === "ar" ? -step : step);
  }

  onMount(() => panel.showModal());
  $effect(() => {
    void at;
    void app.settings.language;
    show();
  });
</script>

<svelte:window onresize={show} />

<dialog id="tour" bind:this={panel} aria-labelledby="tour-title" aria-describedby="tour-text" onclose={() => (app.tour = false)} onkeydown={keys}
  style:left="{place.x}px" style:top="{place.y}px">
  <div class="light" style:left="{light.x}px" style:top="{light.y}px" style:width="{light.w}px" style:height="{light.h}px"></div>
  <div class="card" aria-live="polite">
    <h2 id="tour-title">{w(name)}</h2>
    <p id="tour-text">{w("helps")[name]}</p>
    <footer>
      <span class="soft">{w("stepOf", at + 1, STEPS.length)}</span>
      <span class="gap"></span>
      {#if at}<button onclick={() => go(-1)}>{w("back")}</button>{:else}<button onclick={() => panel.close()}>{w("skip")}</button>{/if}
      <button class="main" onclick={() => (at + 1 < STEPS.length ? go(1) : panel.close())}>{w(at + 1 < STEPS.length ? "next" : "tourEnd")}</button>
    </footer>
  </div>
</dialog>
