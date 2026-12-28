<script lang="ts">
  // The menu of a right click, with menus inside it. It works with the mouse, the keys and screen readers.
  import Check from "@lucide/svelte/icons/check";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import { onDestroy, tick, untrack } from "svelte";
  import { app } from "./app.svelte.ts";
  import type { Item, Menu } from "./menu.ts";

  let { menu: given, closed, gone }: {
    menu: Menu;
    /** Takes the menu away, and goes back to what it was opened on if `back`. */
    closed: (menu: Menu, back: boolean) => void;
    gone?: () => void;
  } = $props();

  // It is drawn anew for every right click.
  const menu = untrack(() => given);

  const GAP = 8; // px between a menu and the edge of the window
  const rtl = app.settings.language === "ar";
  const [into, out] = rtl ? ["ArrowLeft", "ArrowRight"] : ["ArrowRight", "ArrowLeft"];
  const Into = rtl ? ChevronLeft : ChevronRight;

  type Level = { label: string; items: (Item | null)[]; from: HTMLElement | null };
  // The first menu, and those that were opened from it.
  let levels = $state.raw<Level[]>([{ label: menu.label, items: menu.items, from: null }]);
  const panels: HTMLElement[] = $state([]);
  const buttons = (level: number) => [...panels[level].querySelectorAll<HTMLElement>("button")];

  const close = (back = true) => closed(menu, back);
  onDestroy(() => gone?.());

  /** Puts a menu where it fits: beside the item it belongs to, or at the place that was clicked. */
  function put(panel: HTMLElement, from: HTMLElement | null) {
    const { width, height } = panel.getBoundingClientRect();
    let { x, y } = menu;
    if (from) {
      const box = from.getBoundingClientRect();
      const [ahead, behind] = rtl ? [box.left - width + 4, box.right - 4] : [box.right - 4, box.left - width + 4];
      x = ahead >= GAP && ahead + width <= innerWidth - GAP ? ahead : behind;
      y = box.top - 5;
    } else {
      const ahead = rtl ? x - width : x;
      x = ahead >= GAP && ahead + width <= innerWidth - GAP ? ahead : rtl ? x : x - width;
      if (y + height > innerHeight - GAP) y -= height;
    }
    const fit = (at: number, size: number, room: number) => `${Math.max(GAP, Math.min(at, room - size - GAP))}px`;
    panel.style.left = fit(x, width, innerWidth);
    panel.style.top = fit(y, height, innerHeight);
    if (!from) (menu.byKey ? panel.querySelector("button")! : panel).focus({ preventScroll: true });
  }

  async function openFrom(level: number, item: Item, from: HTMLElement, focus: boolean) {
    if (levels[level + 1]?.from !== from) {
      levels = levels.slice(0, level + 1);
      if (!item.items) return;
      levels = [...levels, { label: item.name, items: item.items, from }];
      await tick();
    }
    if (focus) buttons(level + 1)[0].focus();
  }

  function choose(level: number, item: Item, from: HTMLElement) {
    if (item.off) return;
    if (item.items) return void openFrom(level, item, from, true);
    close();
    item.run!();
  }

  function onkeydown(e: KeyboardEvent) {
    e.preventDefault();
    e.stopPropagation();
    const level = levels.length - 1;
    const all = buttons(level);
    const at = all.indexOf(document.activeElement as HTMLElement);
    const to = (k: number) => all[(k + all.length) % all.length].focus();
    if (e.key === "ArrowDown") to(at + 1);
    else if (e.key === "ArrowUp") to(at < 0 ? -1 : at - 1);
    else if (e.key === "Home") to(0);
    else if (e.key === "End") to(-1);
    else if (e.key === "Tab" || (e.key === "Escape" && !level)) close();
    else if (level && (e.key === "Escape" || e.key === out)) {
      const { from } = levels[level];
      levels = levels.slice(0, level);
      from?.focus();
    } else if (at >= 0 && (e.key === "Enter" || e.key === " " || (e.key === into && all[at].ariaHasPopup))) all[at].click();
    else if (e.key.length === 1) {
      const name = (k: HTMLElement) => k.querySelector("span")!.textContent!.trim().toLowerCase();
      [...all.slice(at + 1), ...all.slice(0, at + 1)].find((k) => name(k).startsWith(e.key.toLowerCase()))?.focus();
    }
  }

  const outside = (e: Event) => !panels.some((p) => p?.contains(e.target as Node));
</script>

<svelte:window onblur={() => close(false)} onresize={() => close()} onpointerdowncapture={(e) => outside(e) && close(false)} onscrollcapture={(e) => outside(e) && close(false)} />

{#each levels as { label, items, from }, level (from ?? menu)}
  <!-- The text keeps what is chosen in it while the menu is used. -->
  <!-- svelte-ignore a11y_interactive_supports_focus -->
  <div class="popup" role="menu" aria-label={label} tabindex="-1" bind:this={panels[level]} {@attach (panel) => put(panel, from)} {onkeydown} oncontextmenu={(e) => e.preventDefault()} onmousedown={(e) => e.preventDefault()}>
    {#each items as item}
      {#if item}
        {const { name, icon: Icon, on, one, off, keys, bad, ofBook, items: more } = $derived(item)}
        <!-- Only a mouse that moves counts, as a menu may open under one that rests. -->
        <button role={on === undefined ? "menuitem" : one ? "menuitemradio" : "menuitemcheckbox"} aria-checked={on} tabindex="-1" class={{ bad }} aria-disabled={off || undefined}
          aria-haspopup={more ? "menu" : undefined} aria-expanded={more ? levels[level + 1]?.from != null && levels[level + 1].label === name : undefined}
          onpointermove={(e) => {
            if (e.pointerType !== "mouse" || document.activeElement === e.currentTarget) return;
            e.currentTarget.focus({ preventScroll: true });
            openFrom(level, item, e.currentTarget, false);
          }}
          onclick={(e) => choose(level, item, e.currentTarget)}>
          <i>{#if on}<Check />{:else if Icon}<Icon />{/if}</i><span class={{ naskh: ofBook }} dir={ofBook ? "auto" : undefined}>{name}</span>
          {#if keys}<kbd dir="ltr">{keys}</kbd>{/if}
          {#if more}<Into />{/if}
        </button>
      {:else}<hr>{/if}
    {/each}
  </div>
{/each}
