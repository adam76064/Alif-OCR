<script lang="ts">
  // The dialogs that ask before something is sent, fetched or replaced. They are opened by `ask` in consent.js.
  import { onMount } from "svelte";
  import { w } from "./app.svelte.ts";
  import { attach } from "./consent.js";

  onMount(attach);
</script>

<dialog id="lens" aria-labelledby="lens-title" aria-describedby="lens-text">
  <form method="dialog">
    <h2 id="lens-title">{w("lensTitle")}</h2>
    <div id="lens-text">
      <p>{w("lensSends")}</p>
      <p>{w("lensPrivate")}</p>
      <p>{w("lensUnofficial")}</p>
      <p id="lens-replaces" hidden>{w("lensReplaces")}</p>
    </div>
    <div class="buttons">
      <button value="" class="main">{w("lensNo")}</button>
      <button value="ok">{w("lensYes")}</button>
    </div>
  </form>
</dialog>
<dialog id="ai" aria-labelledby="ai-title">
  <form method="dialog">
    <h2 id="ai-title">{w("aiTitle")}</h2>
    <p id="ai-sends">{w("aiSends")}</p>
    <p id="ai-free">{w("aiFree")}</p>
    <p id="ai-replaces" hidden>{w("lensReplaces")}</p>
    <div class="fields">
      <label for="ai-service">{w("aiService")}</label>
      <select id="ai-service">
        <option value="gemini">Google Gemini</option>
        <option value="claude">Claude (Anthropic)</option>
        <option value="open_ai">OpenAI</option>
        <option value="other">{w("aiOther")}</option>
      </select>
      <label for="ai-address">{w("aiAddress")}</label>
      <input id="ai-address" dir="ltr" spellcheck="false" autocomplete="off" placeholder="https://openrouter.ai/api/v1">
      <label for="ai-model">{w("aiModel")}</label>
      <input id="ai-model" dir="ltr" spellcheck="false" autocomplete="off" list="ai-models">
      <datalist id="ai-models"></datalist>
      <label for="ai-key">{w("aiKey")}</label>
      <div class="key">
        <input id="ai-key" type="password" dir="ltr" autocomplete="off" aria-describedby="ai-key-help">
        <button type="button" id="ai-forget" hidden>{w("aiForget")}</button>
      </div>
      <small id="ai-key-help"></small>
    </div>
    <p id="ai-cost" role="status"></p>
    <p id="ai-problem" role="alert" hidden></p>
    <div class="buttons">
      <button value="" class="main" id="ai-no">{w("lensNo")}</button>
      <button value="ok" id="ai-yes">{w("aiYes")}</button>
    </div>
  </form>
</dialog>
<dialog id="search-picture" aria-labelledby="search-picture-title">
  <form method="dialog">
    <h2 id="search-picture-title">{w("searchTitle")}</h2>
    <p>{w("searchSends")}</p>
    <p>{w("searchHow")}</p>
    <p>{w("searchRights")}</p>
    <div class="buttons">
      <button value="ok" class="main">{w("searchYes")}</button>
      <button value="">{w("cancel")}</button>
    </div>
  </form>
</dialog>
<dialog id="fonts" aria-labelledby="fonts-title">
  <form method="dialog">
    <h2 id="fonts-title">{w("fontTitle")}</h2>
    <div class="fields">
      <label for="font">{w("font")}</label>
      <select id="font"></select>
    </div>
    <p class="note">{w("fontNote")}</p>
    <div class="buttons">
      <button value="ok" class="main">{w("saveNow")}</button>
      <button value="">{w("cancel")}</button>
    </div>
  </form>
</dialog>
<dialog id="get-hadiths" aria-labelledby="get-hadiths-title">
  <form method="dialog">
    <h2 id="get-hadiths-title">{w("hadithGet")}</h2>
      <p id="hadith-broken" hidden>{w("hadithBroken")}</p>
    <p>{w("hadithGetText")}</p>
    <p>{w("hadithGetSource")}</p>
    <div class="buttons">
      <button value="ok" class="main">{w("hadithGetYes")}</button>
      <button value="">{w("cancel")}</button>
    </div>
  </form>
</dialog>
<dialog id="hadith" aria-labelledby="hadith-title">
  <form method="dialog">
    <h2 id="hadith-title">{w("hadithTitle")}</h2>
    <p id="hadith-here" class="said" dir="rtl" lang="ar"></p>
    <!-- svelte-ignore a11y_missing_content (review.js fills it in) -->
    <h3 id="hadith-source"></h3>
    <p id="hadith-there" class="said" dir="rtl" lang="ar"></p>
    <p class="note">{w("hadithNote")}</p>
    <div class="buttons"><button value="" class="main">{w("close")}</button></div>
  </form>
</dialog>
<dialog id="turning" aria-labelledby="turning-title">
  <form method="dialog">
    <h2 id="turning-title">{w("turnTitle")}</h2>
    <p>{w("turnReplaces")}</p>
    <div class="buttons">
      <button value="ok" class="main">{w("turn")}</button>
      <button value="">{w("cancel")}</button>
    </div>
  </form>
</dialog>
<dialog id="cleaning" aria-labelledby="cleaning-title">
  <form method="dialog">
    <h2 id="cleaning-title">{w("startClean")}</h2>
    <fieldset id="steps">
      <legend>{w("steps")}</legend>
      <label class="check"><input type="checkbox" name="split" checked><span>{w("split")}</span></label>
      <label class="check"><input type="checkbox" name="straighten" checked><span>{w("straighten")}</span></label>
      <label class="check"><input type="checkbox" name="trim" checked><span>{w("trim")}</span></label>
      <label class="check"><input type="checkbox" name="whiten" checked><span>{w("whiten")}</span></label>
      <label class="check"><input type="checkbox" name="specks" checked><span>{w("specks")}</span></label>
      <label class="check"><input type="checkbox" name="black_white"><span>{w("blackWhite")}</span></label>
    </fieldset>
    <fieldset>
      <legend>{w("saveAs")}</legend>
      <label class="check"><input type="radio" name="kind" value="pdf" checked><span>{w("onePdf")}</span></label>
      <label class="check"><input type="radio" name="kind" value="folder"><span>{w("pictures")}</span></label>
    </fieldset>
    <div class="buttons">
      <button value="ok" class="main">{w("chooseFiles")}</button>
      <button value="">{w("cancel")}</button>
    </div>
  </form>
</dialog>
