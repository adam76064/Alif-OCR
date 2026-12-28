<script lang="ts">
  // The picture of one page and the tools to correct it. Every move shows at once; the book changes when it is used.
  import Check from "@lucide/svelte/icons/check";
  import Columns2 from "@lucide/svelte/icons/columns-2";
  import CropIcon from "@lucide/svelte/icons/crop";
  import MoveHorizontal from "@lucide/svelte/icons/move-horizontal";
  import RectangleVertical from "@lucide/svelte/icons/rectangle-vertical";
  import Ruler from "@lucide/svelte/icons/ruler";
  import ScanEye from "@lucide/svelte/icons/scan-eye";
  import Sparkles from "@lucide/svelte/icons/sparkles";
  import WandSparkles from "@lucide/svelte/icons/wand-sparkles";
  import { invoke } from "@tauri-apps/api/core";
  import { untrack } from "svelte";
  import { app, watch, w } from "../app.svelte.ts";
  import { info, r, scanOf } from "../review/state.svelte.ts";
  import Switch from "../Switch.svelte";
  import { isGuest } from "../team/team.svelte.ts";
  import { drop, find, join, setFlat, setTilt, sketch, takeTool, use } from "./change.ts";
  import { draw, isWhole, partSize, pull, straightSize, turnedSize, WHOLE, type Crop, type Shape, type Size } from "./shape.ts";
  import { draft, p, picked, shapeNow, type Scope, type Tool } from "./state.svelte.ts";

  const TOOLS: [Tool, typeof Check, string][] = [["split", Columns2, "toolSplit"], ["straighten", Ruler, "toolStraighten"], ["crop", CropIcon, "toolCrop"], ["clean", Sparkles, "toolClean"]];
  const FLAGS = [["whiten", "whiten"], ["specks", "removeSpecks"], ["black_white", "blackWhiteShort"]] as const;
  const FIND = { split: "findFold", straighten: "findTilt", crop: "findEdges", clean: "" };
  const WHOLE_WIDTH: [number, number] = [0, 1];
  const STEP = 0.004; // of the width, for the arrow keys

  const shape = $derived(shapeNow());
  const id = $derived(r.page!.id);
  const scopes = $derived(([["this", w("scopeThis")], ["chosen", w("scopeChosen", picked().length)], ["other", w("scopeOther")], ["all", w("scopeAll")]] as [Scope, string][])
    .filter(([scope]) => scope !== "chosen" || picked().length > 1));

  // ---- the scan

  let scan = $state.raw<{ id: number; image: HTMLImageElement; size: Size } | null>(null);
  let canvas = $state<HTMLCanvasElement>();
  let room = $state([0, 0]);
  /** A flat page as the app makes it. The rest of its shape is drawn here. */
  let flat = $state.raw<{ of: string; image: HTMLImageElement; size: Size } | null>(null);
  const flatShape = $derived(shape?.flat && p.tool !== "split" && !p.original
    ? JSON.stringify({ ...shape, tilt: 0, crop: WHOLE, edges: false, whiten: false, specks: false, black_white: false }) : null);
  const there = $derived.by(() => {
    if (!shape || shape.tilt === null || !shape.crop) return null;
    if (!flatShape) return scan?.id === id ? { ...scan, shape } : null;
    return flat?.of === id + flatShape ? { ...flat, shape: { ...shape, turn: 0, part: WHOLE_WIDTH, part_turn: 0 } } : null;
  });

  $effect(() => {
    if (!flatShape) return;
    const of = id + flatShape;
    if (untrack(() => flat?.of) === of) return;
    const wanted = { id, shape: JSON.parse(flatShape) as Shape };
    let gone = false;
    watch(async () => {
      const image = new Image();
      image.src = URL.createObjectURL(new Blob([await invoke<ArrayBuffer>("try_shape", wanted)]));
      await image.decode();
      URL.revokeObjectURL(image.src);
      if (!gone) flat = { of, image, size: [image.naturalWidth, image.naturalHeight] };
    })();
    return () => void (gone = true);
  });

  $effect(() => {
    const mine = id;
    if (info()?.blank) return;
    const image = new Image();
    image.crossOrigin = "anonymous";
    image.onload = () => {
      if (mine === id) scan = { id: mine, image, size: [image.naturalWidth, image.naturalHeight] };
    };
    image.src = scanOf(mine);
    return () => (image.onload = null);
  });

  /** The whole picture that is shown, in pixels of the scan. */
  const whole = $derived.by((): Size | null => {
    if (!there?.shape) return null;
    if (p.tool === "split" || p.original) return turnedSize(there.size, there.shape);
    return straightSize(partSize(there.size, there.shape), there.shape.tilt!);
  });
  /** Its size on the screen: as large as there is room, but not larger than it is. */
  const wide = $derived(whole ? Math.max(40, Math.min(room[0], (room[1] * whole[0]) / whole[1], whole[0])) : 0);
  const tall = $derived(whole ? (wide * whole[1]) / whole[0] : 0);

  $effect(() => {
    if (!canvas || !there?.shape || !whole) return;
    const dots = window.devicePixelRatio;
    canvas.width = Math.round(wide * dots);
    canvas.height = Math.round(tall * dots);
    draw(canvas, there.image, there.size, there.shape, p.tool === "split" || p.original ? "scan" : "page");
  });

  // ---- cleaning is shown by the app itself, as only it can clean

  let cleaned = $state<string | null>(null);
  const wants = $derived(p.tool === "clean" && !p.original && draft() ? { id, shape: $state.snapshot(shape) } : null);
  $effect(() => {
    if (!wants) return;
    let gone = false;
    watch(async () => {
      const bytes = await invoke<ArrayBuffer>("try_shape", wants);
      if (!gone) cleaned = URL.createObjectURL(new Blob([bytes]));
    })();
    return () => {
      gone = true;
      if (cleaned) URL.revokeObjectURL(cleaned);
      cleaned = null;
    };
  });
  const finished = $derived(p.tool === "clean" && !p.original ? cleaned ?? r.picture : null);

  // ---- the cut and the frame

  const cut = $derived(draft()?.cut ?? (!shape || isWhole(shape) ? 0.5 : shape.part[0] > 0 ? shape.part[0] : shape.part[1]));
  const crop = $derived(shape?.crop ?? WHOLE);
  const frame = $derived([crop[1], 1 - crop[2], 1 - crop[3], crop[0]].map((v) => `${100 * v}%`).join(" "));
  const setCut = (at: number) => sketch("split", {}, Math.min(0.9, Math.max(0.1, at)));

  function follow(e: PointerEvent, to: (x: number, y: number) => void) {
    if (e.button || r.busy) return;
    e.preventDefault();
    const grip = e.currentTarget as HTMLElement;
    grip.focus();
    grip.setPointerCapture(e.pointerId);
    const box = canvas!.getBoundingClientRect();
    const move = (m: PointerEvent) => to((m.clientX - box.left) / box.width, (m.clientY - box.top) / box.height);
    grip.addEventListener("pointermove", move);
    grip.addEventListener("lostpointercapture", () => grip.removeEventListener("pointermove", move), { once: true });
  }

  /** The arrow keys move what has the keyboard; with Shift faster. */
  function nudge(e: KeyboardEvent, to: (x: number, y: number) => void) {
    const way = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!way || r.busy) return;
    e.preventDefault();
    const by = STEP * (e.shiftKey ? 10 : 1);
    to(way[0] * by, way[1] * by);
  }

  const setCrop = (to: Crop) => sketch("crop", { crop: to });
  const corner = (sides: string): [number, number] => [sides.includes("l") ? crop[0] : crop[2], sides.includes("t") ? crop[1] : crop[3]];
  const GRIPS = ["tl", "tr", "bl", "br", "t", "b", "l", "r"];

  const setLean = (degrees: number) => there && setTilt(there.size, Math.round(Math.min(10, Math.max(-10, degrees)) * 10) / 10);
</script>

<section id="bench" aria-label={w("benchName")}>
  <div class="bar">
    <div class="tabs" role="group" aria-label={w("tool")}>
      {#each TOOLS as [tool, Icon, name]}
        <button aria-pressed={p.tool === tool} title={w(name)} disabled={r.busy || isGuest()} onclick={() => takeTool(tool)}><Icon /><span>{w(name)}</span></button>
      {/each}
    </div>
    <span class="gap"></span>
    <button aria-pressed={p.original} title={w("showOriginal")} onclick={() => (p.original = !p.original)}><ScanEye /><span>{w("showOriginal")}</span></button>
  </div>
  <div class="desk">
    <div class="room" bind:clientWidth={null, (v) => (room = [v!, room[1]])} bind:clientHeight={null, (v) => (room = [room[0], v!])}>
      {#if finished}
        <img class="finished" src={finished} alt={w("page", r.book!.pages.findIndex((page) => page.id === id) + 1)}>
      {:else if there}
        <div class="stage" style:width="{wide}px" style:height="{tall}px">
          <canvas bind:this={canvas}></canvas>
          {#if p.original}
            <!-- only the scan -->
          {:else if p.tool === "split"}
            <button class="cutline" style:left="{100 * cut}%" aria-label={w("cutLine")} title={w("cutLine")} disabled={r.busy}
              onpointerdown={(e) => follow(e, (x) => setCut(x))} onkeydown={(e) => nudge(e, (x) => setCut(cut + x))}><MoveHorizontal /></button>
          {:else if p.tool === "straighten"}
            <div class="ruler" aria-hidden="true"></div>
          {:else if p.tool === "crop"}
            <div class="dark" aria-hidden="true"><i style:inset={frame}></i></div>
            <div class="kept" style:inset={frame}>
              {#each GRIPS as sides}
                <button class={sides.split("")} aria-label={w(`grip_${sides}`)} disabled={r.busy}
                  onpointerdown={(e) => follow(e, (x, y) => setCrop(pull(crop, sides, x, y)))}
                  onkeydown={(e) => nudge(e, (x, y) => setCrop(pull(crop, sides, corner(sides)[0] + x, corner(sides)[1] + y)))}></button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </div>
  <div class="controls" hidden={isGuest()}>
    {#if p.tool === "split"}
      <p>{w("splitHow")}</p>
    {:else if p.tool === "straighten"}
      <label class="lean"><span>{w("leanBy")}</span>
        <input type="range" min="-10" max="10" step="0.1" dir="ltr" disabled={!there || r.busy} value={-(shape?.tilt ?? 0)} oninput={(e) => setLean(-e.currentTarget.valueAsNumber)}>
        <output dir="ltr">{(-(shape?.tilt ?? 0) || 0).toFixed(1)}°</output></label>
      <div class="row"><div><strong>{w("flatten")}</strong><span class="soft">{w("flattenMore")}</span></div><Switch on={shape?.flat ?? false} label={w("flatten")} change={setFlat} /></div>
    {:else if p.tool === "crop"}
      <p>{w("cropHow")}</p>
    {:else}
      {#each FLAGS as [flag, name]}
        <div class="row"><div><strong>{w(name)}</strong></div><Switch on={shape?.[flag] ?? false} label={w(name)} change={(on) => sketch("clean", { [flag]: on })} /></div>
      {/each}
    {/if}
    <div class="bar">
      {#if p.tool !== "clean"}<button disabled={!there || r.busy} onclick={() => there && find(there.size)}><WandSparkles />{w(FIND[p.tool])}</button>{/if}
      {#if p.tool === "split" && shape && !isWhole(shape)}<button disabled={r.busy} onclick={() => join()}><RectangleVertical />{w("joinPages")}</button>{/if}
      {#if draft()}<button onclick={drop}>{w("dropChange")}</button>{/if}
    </div>
    <div class="apply">
      <label><span>{w("useFor")}</span>
        <select bind:value={p.scope}>{#each scopes as [scope, name]}<option value={scope}>{name}</option>{/each}</select></label>
      <button class="main" disabled={!there || r.busy || (p.scope === "this" && !draft() && p.tool !== "split")} onclick={() => use(cut)}><Check />{w("use")}</button>
    </div>
  </div>
</section>
