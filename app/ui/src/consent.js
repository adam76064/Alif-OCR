// Asks the person before anything leaves this computer, is fetched or is replaced.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { app, change, inWords, w } from "./app.svelte.ts";

const $ = (id) => document.getElementById(id);

/** Shows a dialog and waits for the person. */
export async function ask(panel) {
  panel.returnValue = "";
  panel.showModal();
  await new Promise((done) => panel.addEventListener("close", done, { once: true }));
  return panel.returnValue === "ok";
}

/**
 * No page is sent anywhere before this returns true. `count` tells how many pages it is about.
 */
export async function agreeTo(reader, count, replaces = false) {
  if (reader === "lens") {
    $("lens-replaces").hidden = !replaces;
    return ask($("lens"));
  }
  return reader !== "ai" || askForAi(count, replaces);
}

/** Lets the person choose the AI service without sending anything. */
export const setUpAi = () => askForAi(null);

let ai = null; // the saved AI settings, without the key, and the models whose prices are known
let aiPages = null; // how many pages are about to be sent

/** Without `count` it is only about the settings. */
async function askForAi(count, replaces = false) {
  ai = await invoke("ai");
  aiPages = null;
  $("ai-replaces").hidden = !replaces;
  $("ai-sends").hidden = $("ai-cost").hidden = !count;
  $("ai-yes").textContent = w(count ? "aiYes" : "keep");
  $("ai-no").textContent = w(count ? "lensNo" : "cancel");
  $("ai-title").textContent = w(count ? "aiTitle" : "setAiTitle");
  // Before pages are sent, the button that stands out is the one that sends nothing.
  $("ai-no").classList.toggle("main", Boolean(count));
  $("ai-yes").classList.toggle("main", !count);
  $("ai-problem").hidden = true;
  $("ai-key").value = "";
  $("ai-service").value = ai.service;
  $("ai-address").value = ai.address;
  showService(ai.model);
  // Counting the pages of large files takes a moment, and files that cannot be opened are told of later.
  if (count) Promise.resolve(count()).catch(() => null).then((pages) => {
    aiPages = pages;
    showCost();
  });
  return ask($("ai"));
}

/** Shows what belongs to the chosen service. */
function showService(model) {
  const service = $("ai-service").value;
  const known = ai.known.filter((k) => k.service === service);
  $("ai-models").replaceChildren(...known.map((k) => new Option("", k.model)));
  $("ai-model").value = model || known[0]?.model || "";
  $("ai-free").hidden = service !== "gemini";
  $("ai-address").hidden = $("ai-address").labels[0].hidden = service !== "other";
  showKey();
  showCost();
}

function showKey() {
  const kept = ai.has_key && $("ai-service").value === ai.service && $("ai-address").value === ai.address;
  $("ai-forget").hidden = !ai.has_key;
  $("ai-key").placeholder = kept ? w("aiKept") : "";
  $("ai-key-help").textContent = w("aiKeyHelp", w("aiKeyFrom")[$("ai-service").value]);
}

function showCost() {
  const model = $("ai-model").value.trim();
  const known = ai.known.find((k) => k.service === $("ai-service").value && k.model === model);
  $("ai-cost").textContent = known ? w("aiCost", aiPages, ...known.page.map((p) => p * (aiPages ?? 100))) : w("aiCostUnknown", aiPages);
}

/** Connects the dialogs with their markup, once that is there. */
export function attach() {
  $("ai").querySelector("form").addEventListener("submit", async (e) => {
    if (e.submitter?.value !== "ok") return;
    // It stays open until the settings are right.
    e.preventDefault();
    const [service, model, address, key] = ["service", "model", "address", "key"].map((f) => $(`ai-${f}`).value.trim());
    try {
      await invoke("set_ai", { settings: { service, model, address: service === "other" ? address : "", key } });
      $("ai-key").value = "";
      $("ai").close("ok");
    } catch (error) {
      $("ai-problem").textContent = inWords(String(error));
      $("ai-problem").hidden = false;
    }
  });
  $("ai-service").onchange = () => showService();
  $("ai-model").oninput = showCost;
  $("ai-address").oninput = showKey;
  // Enter would press the first button, and lose the key just typed.
  for (const input of $("ai").querySelectorAll("input")) {
    input.onkeydown = (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault();
      $("ai-yes").focus();
    };
  }
  $("ai-forget").onclick = async () => {
    await invoke("forget_ai");
    ai.has_key = false;
    $("ai-key").value = "";
    showKey();
  };
  listen("hadiths", ({ payload }) => {
    if (app.task) app.task.done = payload;
  });
}

/** Turns the search for hadiths on or off. The books are fetched the first time, or again when they are broken. */
export async function setHadiths(on, broken = false) {
  if (on && (broken || !(await invoke("has_hadiths")))) {
    await change({ hadiths: false });
    $("hadith-broken").hidden = !broken;
    if (!(await ask($("get-hadiths")))) return;
    app.task = { text: w("hadithGetting"), done: 0, total: 100 };
    try {
      await invoke("get_hadiths");
    } catch (e) {
      app.task = null;
      throw e;
    }
    app.task = { text: w("hadithReady") };
  }
  await change({ hadiths: on });
}
