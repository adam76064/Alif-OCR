<script lang="ts">
  // The markup of the review. What it does is in review.js, which fills it in.
  import { onMount } from "svelte";
  import { app, w } from "./app.svelte.ts";
  import NoteStrip from "./NoteStrip.svelte";
  import { attach, redraw } from "./review.js";

  onMount(() => void attach());
  $effect(() => {
    const { language, offer, hadiths, lens } = app.settings;
    void [language, offer, hadiths, lens];
    redraw();
  });
</script>

<!-- It stays there while another screen is shown, so that the place in the book is kept. -->
<main id="review" class={["screen", { away: app.screen !== "review" }]} inert={app.screen !== "review"}>
<NoteStrip note={app.note} close={() => (app.note = null)} />
<div id="paused" class="strip" hidden>
  <span id="paused-text" role="status"></span>
  <!-- svelte-ignore a11y_consider_explicit_label (review.js fills them in) -->
  <button id="go-on" class="main"></button>
  <!-- svelte-ignore a11y_consider_explicit_label -->
  <button id="go-offline"></button>
</div>
<div id="sides">
  <nav aria-label={w("pages")}><ol id="pages"></ol></nav>
  <section id="text-side" aria-label={w("text")}>
    <div class="tools">
      <button id="next-doubt" aria-keyshortcuts="F8" title="F8">{w("nextDoubt")}</button>
      <span id="doubts" role="status"></span>
      <span class="gap"></span>
      <select id="again" aria-label={w("again")}>
        <option value="" selected hidden>{w("again")}</option>
        <option value="offline">{w("againOffline")}</option>
        {#if app.hasScreenAi}<option value="screen_ai">{w("againScreenAi")}</option>{/if}
        {#if app.settings.lens}<option value="lens">{w("againLens")}</option>{/if}
        {#if app.settings.ai}<option value="ai">{w("againAi")}</option>{/if}
      </select>
      <select id="tashkeel" aria-label={w("tashkeel")}>
        <option value="" selected hidden>{w("tashkeel")}</option>
        <option value="paragraph">{w("tashkeelParagraph")}</option>
        <option value="page">{w("tashkeelPage")}</option>
      </select>
      <div id="format" role="toolbar" aria-label={w("format")}>
        <select id="kind" aria-label={w("kind")}>
          <option value="body">{w("kindBody")}</option>
          <option value="heading">{w("heading")}</option>
          <option value="verse">{w("kindVerse")}</option>
          <option value="footnote">{w("footnote")}</option>
          <option value="table">{w("table")}</option>
          <option value="caption">{w("kindCaption")}</option>
          <option value="header">{w("kindHeader")}</option>
        </select>
        <button id="bold" aria-pressed="false" aria-label={w("bold")}><b>{w("boldSign")}</b></button>
        <button data-align="start" aria-pressed="false" aria-label={w("alignStart")}><svg viewBox="0 0 16 12" aria-hidden="true"><path d="M0 1h16M6 6h10M0 11h16"/></svg></button>
        <button data-align="center" aria-pressed="false" aria-label={w("alignCenter")}><svg viewBox="0 0 16 12" aria-hidden="true"><path d="M0 1h16M3 6h10M0 11h16"/></svg></button>
        <button data-align="end" aria-pressed="false" aria-label={w("alignEnd")}><svg viewBox="0 0 16 12" aria-hidden="true"><path d="M0 1h16M0 6h10M0 11h16"/></svg></button>
        <button id="starts" aria-pressed="false">{w("starts")}</button>
      </div>
      <div id="table" role="toolbar" aria-label={w("table")} hidden>
        <button data-change="add_row">{w("addRow")}</button>
        <button data-change="add_column">{w("addColumn")}</button>
        <button data-change="remove_row">{w("removeRow")}</button>
        <button data-change="remove_column">{w("removeColumn")}</button>
        <button data-change="merge_next">{w("mergeNext")}</button>
        <button data-change="merge_below">{w("mergeBelow")}</button>
        <button data-change="split">{w("splitCells")}</button>
      </div>
    </div>
    <div id="lines"></div>
  </section>
  <section id="image-side" aria-label={w("image")}>
    <div class="tools">
      <button id="previous">{w("previous")}</button>
      <span id="place"></span>
      <button id="next">{w("next")}</button>
      <span class="gap"></span>
      <button id="mark-picture" title={w("markPictureLong")} aria-pressed="false">{w("markPicture")}</button>
      <button id="turn">{w("turn")}</button>
      <button id="smaller" aria-label={w("smaller")}>−</button>
      <button id="larger" aria-label={w("larger")}>+</button>
      <button id="fit">{w("fit")}</button>
    </div>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (so that the arrow keys move the picture) -->
    <div id="scroll" tabindex="0" role="region" aria-label={w("image")}><div id="sheet"><img id="image" alt=""><div id="boxes" aria-hidden="true"></div></div></div>
  </section>
</div>
</main>
