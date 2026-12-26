"use strict";
const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const dialog = window.__TAURI__.dialog;
const $ = (id) => document.getElementById(id);

const SURE = 0.85; // below this a line without marked words is still marked for checking
const TYPING_PAUSE = 700; // ms before a change is saved while typing
const PATIENCE = 20000; // ms without news from an online service before the person is told
const PICTURES = ["png", "jpg", "jpeg", "tif", "tiff", "bmp", "webp"];

let language = localStorage.getItem("language") ?? (navigator.language.startsWith("ar") ? "ar" : "en");
let book = null; // { title, path, pages }
let current = null; // { id, page }
let zoom = null; // null fits the width
let lastWork = null;
let turned = 0; // counts turned pages, whose pictures must be loaded again
let working = false; // pages are being opened or read

const w = (key, ...values) => {
  const word = WORDS[language][key];
  return typeof word === "function" ? word(...values) : word;
};

// ---- words and messages

function showLanguage() {
  document.documentElement.lang = language;
  document.documentElement.dir = language === "ar" ? "rtl" : "ltr";
  for (const el of document.querySelectorAll("[data-t]")) el.textContent = w(el.dataset.t);
  for (const el of document.querySelectorAll("[data-hint]")) el.title = w(el.dataset.hint);
  for (const el of document.querySelectorAll("[data-label]")) el.setAttribute("aria-label", w(el.dataset.label));
  $("language").lang = language === "ar" ? "en" : "ar";
  if (lastWork) showWork(lastWork);
  if (book) {
    showPages();
    showLines();
  }
}

function say(text, done, total) {
  $("status").hidden = !text;
  $("status-text").textContent = text ?? "";
  const bar = $("progress");
  bar.hidden = done === undefined;
  if (done !== undefined) {
    bar.max = total;
    bar.value = done;
  }
}

function problem(error) {
  $("problem").hidden = !error;
  $("problem-text").textContent = error ? inWords(String(error)) : "";
}

/** Errors come in English; the interface may not be. */
function inWords(error) {
  for (const [form, say] of w("errors")) {
    const found = error.match(form);
    if (found) return say(found[1], error);
  }
  return error[0].toUpperCase() + error.slice(1);
}

const guard = (work) => async (...values) => {
  try {
    problem(null);
    await work(...values);
  } catch (e) {
    problem(e);
  }
};

// ---- opening and saving

async function pickFiles() {
  return dialog.open({ multiple: true, filters: [{ name: w("documents"), extensions: ["pdf", ...PICTURES] }] });
}

async function start(files, saveTo) {
  await saveTyping();
  // A saved book can be picked here too, where the system lets people see every file.
  const path = files.find((f) => /\.alif$/i.test(f));
  if (path) return openAndShow("open_book", { path }, true);
  const reader = document.querySelector("[name=reader]:checked").value;
  if (!(await agreeTo(reader, () => invoke("pages_in", { files })))) return;
  await openAndShow("new_book", { files, saveTo, fix: $("fix").checked, reader, verses: $("fix-verses").checked });
}

// ScreenAI is only offered where the person has a copy of it.
let hasScreenAi = false;
const askForScreenAi = invoke("screen_ai").then((has) => {
  hasScreenAi = has;
  for (const el of document.querySelectorAll("[data-screen-ai]")) el.hidden = !has;
});

/** Shows a dialog and waits for the person. */
async function ask(panel) {
  panel.returnValue = "";
  panel.showModal();
  await new Promise((done) => panel.addEventListener("close", done, { once: true }));
  return panel.returnValue === "ok";
}

/**
 * No page is sent anywhere before this returns true. `count` tells how many pages it is about.
 */
async function agreeTo(reader, count, replaces = false) {
  if (reader === "lens") {
    $("lens-replaces").hidden = !replaces;
    return ask($("lens"));
  }
  return reader !== "ai" || agreeToAi(count, replaces);
}

let ai = null; // the saved AI settings, without the key, and the models whose prices are known
let aiPages = null; // how many pages are about to be sent

async function agreeToAi(count, replaces) {
  ai = await invoke("ai");
  aiPages = null;
  $("ai-replaces").hidden = !replaces;
  $("ai-problem").hidden = true;
  $("ai-key").value = "";
  $("ai-service").value = ai.service;
  $("ai-address").value = ai.address;
  showService(ai.model);
  // Counting the pages of large files takes a moment, and files that cannot be opened are told of later.
  Promise.resolve(count()).catch(() => null).then((pages) => {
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

async function readAgain(reader) {
  await saveTyping();
  const { id } = current;
  if (!(await agreeTo(reader, () => 1, current.page.lines.length > 0))) return;
  await invoke("read_again", { id, reader });
  working = true;
  book = await invoke("book");
  showPages();
}

const retry = guard(async () => {
  await invoke("read_again", { id: current.id, reader: "offline" });
  working = true;
  book = await invoke("book");
  await showPage(current.id);
});

const resume = (offline) => guard(async () => {
  // Pages that have a text already are to be read again.
  const replaces = (reader) => book.pages.some((p) => p.engine && p.wanted === reader);
  if (!offline) for (const reader of book.online) if (!(await agreeTo(reader, unread, replaces(reader)))) return;
  await invoke("resume", { offline });
  working = true;
  book = await invoke("book");
  showPages();
})();

const openFiles = guard(async () => {
  const files = await pickFiles();
  if (files) await start(files, null);
});

const straightToWord = guard(async () => {
  const files = await pickFiles();
  if (!files) return;
  const saveTo = await pickTarget(files[0].replace(/\.[^.\\/]*$/, ""));
  if (saveTo) await start(files, saveTo);
});

const openBook = guard(async () => {
  const path = await dialog.open({ filters: [{ name: w("book"), extensions: ["alif"] }] });
  if (!path) return;
  await saveTyping();
  await openAndShow("open_book", { path }, true);
});

const cleanOnly = guard(async () => {
  const panel = $("cleaning");
  if (!(await ask(panel))) return;
  const steps = Object.fromEntries([...$("steps").querySelectorAll("input")].map((i) => [i.name, i.checked]));
  const files = await pickFiles();
  if (!files) return;
  const name = `${files[0].replace(/\.[^.\\/]*$/, "")} - ${w("cleanName")}`;
  const kind = panel.querySelector("[name=kind]:checked").value;
  const filters = [{ name: w("pdf"), extensions: ["pdf"] }];
  // The folder is made by the app, so its name is asked for the same way as a file's.
  let to = await dialog.save(kind === "pdf" ? { defaultPath: `${name}.pdf`, filters } : { defaultPath: name });
  if (!to) return;
  if (kind === "pdf" && !/\.pdf$/i.test(to)) to += ".pdf";
  if (kind === "folder") to = to.replace(/\.pdf$/i, "");
  await invoke("clean", { files, steps, to });
});

const stopCleaning = guard(async () => {
  await invoke("stop_cleaning");
  lastWork = null;
  $("stop").hidden = true;
  say(w("stopped"));
});

const goHome = guard(async () => {
  await saveTyping();
  await invoke("close_book");
  book = current = lastWork = null;
  say(null);
  $("title").textContent = "";
  $("start").hidden = false;
  $("review").hidden = $("home").hidden = $("paused").hidden = true;
  $("save").disabled = $("undo").disabled = true;
});

// The font of a Word file when none is like the book.
const USUAL_FONT = "Times New Roman";

async function pickTarget(name) {
  const path = await dialog.save({
    defaultPath: `${name}.docx`,
    filters: [["word", "docx"], ["searchable", "pdf"], ["ebook", "epub"], ["plain", "txt"], ["data", "json"]]
      .map(([name, ending]) => ({ name: w(name), extensions: [ending] })),
  });
  return path && !/\.(docx|pdf|epub|txt|json)$/i.test(path) ? `${path}.docx` : path;
}

// The font for the Arabic text of a Word or EPUB file, or undefined when the person changes their mind.
async function pickFont() {
  say(w("findingFont"));
  const { names, closest, chosen } = await invoke("fonts").finally(() => say(null));
  const list = $("font");
  const like = new Option(closest ? w("fontLike", closest) : w("fontUnlike", USUAL_FONT), "");
  const others = [...new Set([USUAL_FONT, ...names, ...(chosen ? [chosen] : [])])].sort((a, b) => a.localeCompare(b));
  const here = (name) => name === USUAL_FONT || names.includes(name);
  list.replaceChildren(like, ...others.map((name) => new Option(here(name) ? name : w("fontGone", name), name)));
  list.value = chosen ?? "";
  if (!(await ask($("fonts")))) return undefined;
  if (list.value !== (chosen ?? "")) await invoke("set_font", { name: list.value || null });
  return list.value || closest;
}

const save = guard(async () => {
  await saveTyping();
  const path = await pickTarget(book.path.replace(/\.alif$/, ""));
  if (!path) return;
  const font = /\.(docx|epub)$/i.test(path) ? await pickFont() : null;
  if (font === undefined) return;
  await invoke("export", { path, font });
  book = await invoke("book");
  const missing = unread() + book.pages.filter((p) => p.error).length;
  say(missing ? w("savedPart", path, missing) : w("savedTo", path));
});

let changing = false; // one book is making way for another

async function openAndShow(command, what, fromFile) {
  changing = true;
  try {
    await invoke(command, what);
    lastWork = null;
    say(null);
    await showBook(fromFile);
  } finally {
    changing = false;
  }
  if (lastWork) {
    // What was told in between was passed over, and counted the pages of the book before.
    book = await invoke("book");
    showPages();
    if (!current && book.pages.length) await showPage(book.pages[0].id);
    if (lastWork) showWork(lastWork);
  }
  // The work can fail before the book is shown.
  await showTrouble();
}

async function showBook(fromFile = false) {
  book = await invoke("book");
  working = unread() > 0 && !(fromFile && book.online.length);
  current = null;
  $("start").hidden = true;
  $("review").hidden = $("home").hidden = false;
  $("save").disabled = $("undo").disabled = false;
  $("title").textContent = book.title;
  $("lines").replaceChildren();
  $("boxes").replaceChildren();
  $("image").removeAttribute("src");
  showPages();
  if (book.pages.length) await showPage(book.pages[0].id);
}

// ---- progress

const state = (p) => (p.error ? "failed" : p.wanted ? "waiting" : "ready");
/** Pages still to be read, also those not taken from their files yet. */
const unread = () => book.pages.filter((p) => p.wanted).length + book.unopened;

let slow; // tells of a service that takes long to answer

function showWork(work) {
  lastWork = work;
  $("stop").hidden = work.step !== "cleaning";
  if (work.step === "cleaning") say(w("cleaning", work.done, work.total), work.done, work.total);
  if (work.step === "opening") say(w("opening", work.done, work.total), work.done, work.total);
  if (work.step === "preparing") say(w("preparing"));
  clearTimeout(slow);
  if (work.step === "reading") {
    say(w("reading", work.done, work.total), work.done, work.total);
    const online = book?.pages.some((p) => p.wanted && p.wanted !== "offline");
    if (online) slow = setTimeout(() => say(`${w("reading", work.done, work.total)}. ${w("slow")}`, work.done, work.total), PATIENCE);
  }
  if (work.step === "finished") sayFinished(work.saved);
}

function sayFinished(saved) {
  const failed = book?.pages.filter((p) => p.error).length ?? 0;
  if (saved) say(failed ? w("savedPart", saved, failed) : w("savedTo", saved));
  else say(failed ? w("finishedPart", failed) : w("finished"));
}

listen("work", guard(async ({ payload }) => {
  working = !["finished", "failed"].includes(payload.step);
  if (payload.step === "failed") {
    lastWork = null;
    $("stop").hidden = true;
    say(null);
    problem(payload.message);
    if (book && !changing) await showTrouble();
    return;
  }
  showWork(payload);
  if (!book || changing) return;
  const before = current && state(book.pages.find((p) => p.id === current.id));
  book = await invoke("book");
  showPages();
  if (payload.step === "finished") sayFinished(payload.saved);
  if (!current && book.pages.length) await showPage(book.pages[0].id);
  else if (current && before !== state(book.pages.find((p) => p.id === current.id))) await showPage(current.id);
  else if (current && payload.step === "finished") await refreshKinds();
}));

/** Tells why the work on the book failed, if it did. */
async function showTrouble() {
  const now = await invoke("book").catch(() => null);
  if (!now?.trouble) return;
  book = now;
  working = false;
  const { trouble } = book;
  if (book.pages.length) showPages();
  // Nothing could be opened, so there is no book to show.
  else await goHome();
  problem(trouble);
}

/** Reading the whole book can show that a page header is really a title. */
async function refreshKinds() {
  const { lines } = await invoke("page", { id: current.id });
  if (lines.every((l, i) => l.role === current.page.lines[i]?.role)) return;
  await showPage(current.id, cursor);
}

// ---- pages

function showPages() {
  const list = $("pages");
  while (list.children.length > book.pages.length) list.lastChild.remove();
  book.pages.forEach((p, i) => {
    let button = list.children[i]?.firstChild;
    if (!button) {
      button = document.createElement("button");
      button.append(document.createElement("span"), document.createElement("small"));
      const item = document.createElement("li");
      item.append(button);
      list.append(item);
    }
    button.onclick = guard(() => showPage(p.id));
    button.firstChild.textContent = w("page", i + 1);
    button.lastChild.textContent = state(p) !== "ready" ? w(state(p)) : p.doubts ? w("toCheck", p.doubts) : "";
    button.dataset.state = state(p);
    if (p.id === current?.id) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  });
  const at = book.pages.findIndex((p) => p.id === current?.id);
  $("place").textContent = at < 0 ? "" : w("place", at + 1, book.pages.length);
  const left = book.pages.reduce((sum, p) => sum + p.doubts, 0);
  $("doubts").textContent = book.pages.some((p) => p.engine) ? w("doubts", left) : "";
  $("next-doubt").disabled = !left;
  const waiting = unread();
  $("paused").hidden = working || !waiting;
  $("paused-text").textContent = w({ lens: "pausedLens", ai: "pausedAi" }[book.online[0]] ?? "paused", waiting);
  $("go-on").textContent = w({ lens: "goLens", ai: "goAi" }[book.online[0]] ?? "goOn");
  $("go-offline").hidden = !book.online.length;
  $("go-offline").textContent = w(book.online.includes("screen_ai") ? "goBuiltIn" : "goOffline");
  $("again").disabled = !current || lastWork?.step === "opening" || Boolean(book.pages.find((p) => p.id === current.id)?.wanted);
  $("turn").disabled = $("mark-picture").disabled = $("tashkeel").disabled = $("again").disabled;
  $("previous").disabled = at <= 0;
  $("next").disabled = at < 0 || at >= book.pages.length - 1;
}

// Every book numbers its pages from 1, so the book is part of the address.
const pageAddress = (id) => `${convertFileSrc(String(id), "page")}?${encodeURIComponent(book.path)}&${turned}`;

const pictureAddress = (id) => `${convertFileSrc(`picture-${id}`, "page")}?${encodeURIComponent(book.path)}`;

async function showPage(id, line) {
  await saveTyping();
  const page = await invoke("page", { id });
  const moved = current?.id !== id;
  current = { id, page };
  if (moved) {
    $("image").src = pageAddress(id);
    $("scroll").scrollTop = 0;
    $("text-side").scrollTop = 0;
  }
  showPages();
  $("pages").querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  showLines();
  showZoom();
  if (line) field(line)?.focus();
}

const turn = (step) => guard(async () => {
  const at = book.pages.findIndex((p) => p.id === current.id) + step;
  if (book.pages[at]) await showPage(book.pages[at].id);
})();

// ---- lines and their boxes

let cursor = null; // the line last typed in or clicked, which the formatting works on
let chosen = []; // the lines the formatting changes

const field = (id) => $("lines").querySelector(`[data-id="${id}"]`);
const box = (id) => $("boxes").querySelector(`[data-id="${id}"]`);

const needsCheck = (line) => !line.reviewed && (line.doubts.length > 0 || line.confidence < SURE);

/** Whether a page looks upside down or on its side. Upright print is read with a certainty of 0.94 and more,
    a manuscript with 0.86, and turned pages with less than 0.75 or as tall lines of a letter or two. */
function looksTurned({ lines }) {
  if (lines.length < 3 || lines.some((l) => l.reviewed)) return false;
  const tall = lines.filter(({ bbox: b }) => b.y1 - b.y0 > 1.5 * (b.x1 - b.x0)).length;
  const letters = lines.reduce((n, l) => n + l.ocr_text.length, 0);
  const sure = lines.reduce((n, l) => n + l.confidence * l.ocr_text.length, 0);
  return tall * 2 > lines.length || sure < 0.78 * letters;
}

/** A word without its tashkeel, when the app added some: that does not settle a doubt about the letters. */
const asRead = (line, word) => (line.vowelled ? word.replace(/[\u064B-\u0652\u0670]/g, "") : word);

/** Where the unsure words are in `text`: start, end, and which word of the line as read. Words already
    changed while typing are skipped. */
function doubtPlaces(line, text) {
  if (line.reviewed) return [];
  const words = line.ocr_text.match(/\S+/g) ?? [];
  const now = [...text.matchAll(/\S+/g)];
  const places = [];
  let from = 0;
  words.forEach((word, i) => {
    const at = now.findIndex((m, k) => k >= from && asRead(line, m[0]) === asRead(line, word));
    if (at < 0) return;
    from = at + 1;
    if (line.doubts.includes(i)) places.push([now[at].index, now[at].index + now[at][0].length, i]);
  });
  return places;
}

/** Colours the unsure words behind the text of a line. */
function showDoubts(line, f) {
  const back = f.previousElementSibling;
  const parts = [];
  let from = 0;
  for (const [a, b] of doubtPlaces(line, f.value)) {
    const word = document.createElement("mark");
    word.textContent = f.value.slice(a, b);
    parts.push(f.value.slice(from, a), word);
    from = b;
  }
  back.replaceChildren(...parts, f.value.slice(from));
}

function describe(line, n) {
  const parts = [w("line", n)];
  if (["heading", "footnote", "header", "page_number", "verse", "table"].includes(line.role)) parts.push(w(line.role));
  if (line.reviewed) parts.push(w("reviewed"));
  else if (needsCheck(line)) {
    const words = doubtPlaces(line, line.text).map(([a, b]) => line.text.slice(a, b));
    parts.push(words.length ? `${w("check")}: ${words.join(" ")}` : w("check"));
  }
  return parts.join("، ");
}

function mark(line, n) {
  const f = field(line.id);
  f.setAttribute("aria-label", describe(line, n));
  const kind = line.reviewed ? "reviewed" : needsCheck(line) ? "check" : "";
  showDoubts(line, f);
  f.parentElement.dataset.kind = kind;
  f.parentElement.title = kind && w(kind);
  box(line.id).dataset.kind = kind;
}

/**
 * Whether the built-in reader could hardly read this page, as happens with handwriting. On printed sample pages it
 * was sure of its letters by 0.95 or more on average, on handwritten ones by 0.85 or less. Tashkeel is harder to be
 * sure of: a poor but well-read scan full of it gave 0.84, and handwriting taken for such text 0.53.
 */
function hardToRead(info, lines) {
  if (info.engine !== "waraqa-v1" || info.wanted) return false;
  const read = lines.filter((l) => /\p{Script=Arabic}/u.test(l.ocr_text));
  const letters = read.reduce((sum, l) => sum + l.ocr_text.length, 0);
  // Once most of it was checked, there is nothing to offer.
  const checked = read.filter((l) => l.reviewed).length * 2 > read.length;
  const marks = read.reduce((sum, l) => sum + (l.ocr_text.match(/\p{M}/gu)?.length ?? 0), 0);
  const least = marks > 0.15 * letters ? 0.7 : 0.9;
  return letters > 100 && !checked && read.reduce((sum, l) => sum + l.confidence * l.ocr_text.length, 0) < least * letters;
}

function showLines() {
  if (!current) return;
  const info = book.pages.find((p) => p.id === current.id);
  const { lines, width, height } = current.page;
  const texts = document.createDocumentFragment();
  const marks = document.createDocumentFragment();
  if (!lines.length) {
    const note = document.createElement("p");
    note.className = "note";
    note.textContent = info.error ? `${w("failed")}: ${inWords(info.error)}` : info.wanted ? w("notYet") : w("noText");
    texts.append(note);
    // A page whose picture could not be opened has nothing to read again.
    if (/^(reading failed|Non-zero)/.test(info.error ?? "")) {
      const again = document.createElement("button");
      again.textContent = w("retry");
      again.onclick = retry;
      texts.append(again);
    }
  } else if (looksTurned(current.page)) {
    const note = document.createElement("p");
    note.className = "note";
    note.textContent = w("wrongWay");
    texts.append(note);
  } else if (hardToRead(info, lines)) {
    const note = document.createElement("p");
    note.className = "note hard";
    const offer = (words, reader) => {
      const button = document.createElement("button");
      button.textContent = w(words);
      button.onclick = guard(() => readAgain(reader));
      return button;
    };
    note.append(w("hard"));
    if (hasScreenAi) note.append(offer("hardScreenAi", "screen_ai"));
    note.append(offer("hardLens", "lens"));
    texts.append(note);
  }
  const tables = new Map();
  for (const line of lines) {
    const row = document.createElement("div");
    row.className = `line ${line.role}${line.starts_paragraph ? " first" : ""}`;
    const f = document.createElement("textarea");
    f.rows = 1;
    // A number in a table stands where the words of its column stand.
    f.dir = inTable(line) && !/\p{L}/u.test(line.text) ? "" : "auto";
    f.spellcheck = false;
    f.value = line.text;
    f.dataset.id = line.id;
    const back = document.createElement("div");
    back.className = "back";
    back.dir = f.dir;
    back.setAttribute("aria-hidden", "true");
    const hint = document.createElement("div");
    hint.className = "hint";
    // The words inside a picture are saved only as part of it.
    const out = (["header", "page_number"].includes(line.role) && !isPicture(line)) || (line.role === "figure" && line.text);
    hint.textContent = out ? w("leftOut") : "";
    const quran = document.createElement("div");
    quran.className = "hint quran";
    // Told once for every paragraph, poem and table.
    const added = document.createElement("div");
    added.className = "hint added";
    if (line.vowelled && !toldAbove(lines, line)) added.textContent = w("tashkeelAdded");
    const hadith = document.createElement("div");
    hadith.className = "hint hadith";
    row.append(back, f, hint, quran, hadith, added);
    if (isPicture(line)) row.append(showPicture(line, f));
    if (line.bold) row.classList.add("bold");
    if (line.align) row.classList.add(line.align);
    // The halves of a verse stand side by side, as in the book.
    const before = texts.lastElementChild;
    if (inTable(line)) cellFor(line, tables, texts).append(row);
    else if (line.role === "verse" && !line.starts_paragraph && before?.classList.contains("verse-row")) before.append(row);
    else if (line.role === "verse") {
      const pair = document.createElement("div");
      pair.className = "verse-row";
      pair.dir = "rtl";
      pair.append(row);
      texts.append(pair);
    } else texts.append(row);
    const b = document.createElement("div");
    b.dataset.id = line.id;
    const { x0, y0, x1, y1 } = line.bbox;
    b.style.cssText = `left:${(100 * x0) / width}%;top:${(100 * y0) / height}%;width:${(100 * (x1 - x0)) / width}%;height:${(100 * (y1 - y0)) / height}%`;
    // The empty line of a new cell has the place of its neighbour, which stays on top.
    if (line.text) marks.append(b);
    else marks.prepend(b);
  }
  $("lines").replaceChildren(texts);
  $("boxes").replaceChildren(marks);
  lines.forEach((line, i) => mark(line, i + 1));
  if (!lines.some((l) => l.id === cursor)) cursor = null;
  choose(cursor === null ? [] : paragraphOf(cursor));
  growAll();
  guard(showNotes)();
  guard(showVerses)();
  guard(showHadiths)();
}

/** A picture in the page has no text of its own. One that is left out of the saved files has another kind. */
const isPicture = (line) => !line.text && !line.ocr_text && !line.cell;

/** Shows a picture as cut from the page, with a button to leave it out of the saved files or put it back. */
function showPicture(line, f) {
  const { width, height } = current.page;
  const { x0, y0, x1, y1 } = line.bbox;
  const kept = line.role === "figure";
  f.hidden = true;
  const frame = document.createElement("div");
  frame.className = "picture";
  const part = document.createElement("div");
  part.role = "img";
  part.ariaLabel = w("picture");
  part.style.width = `${(100 * (x1 - x0)) / width}%`;
  if (line.better) {
    part.style.aspectRatio = `${line.better.width} / ${line.better.height}`;
    part.style.backgroundImage = `url("${pictureAddress(line.better.id)}")`;
    part.style.backgroundSize = "100% 100%";
  } else {
    part.style.aspectRatio = `${x1 - x0} / ${y1 - y0}`;
    part.style.backgroundImage = `url("${pageAddress(current.id)}")`;
    part.style.backgroundSize = `${(100 * width) / (x1 - x0)}% ${(100 * height) / (y1 - y0)}%`;
    const at = (from, size, whole) => (whole > size ? (100 * from) / (whole - size) : 0);
    part.style.backgroundPosition = `${at(x0, x1 - x0, width)}% ${at(y0, y1 - y0, height)}%`;
  }
  const buttons = document.createElement("div");
  buttons.className = "buttons";
  const add = (word, act) => {
    const button = document.createElement("button");
    button.textContent = w(word);
    button.onclick = act;
    buttons.append(button);
  };
  add(kept ? "pictureOut" : "pictureBack", () => format({ role: kept ? "header" : "figure" }, [line.id]));
  if (kept) {
    add("pictureSearch", () => searchPicture(line.id));
    add("picturePaste", () => changePicture(line.id, "better_picture", { file: null }));
    add("pictureFile", () => pictureFromFile(line.id));
  }
  if (kept && line.better) add("pictureAsPrinted", () => changePicture(line.id, "picture_as_printed"));
  frame.classList.toggle("out", !kept);
  frame.append(part);
  if (line.better) {
    const sizes = document.createElement("small");
    const size = (a, b) => `\u2066${Math.round(a)} × ${Math.round(b)}\u2069`;
    sizes.textContent = w("pictureSizes", size(line.better.width, line.better.height), size(x1 - x0, y1 - y0));
    frame.append(sizes);
  }
  frame.append(buttons);
  return frame;
}

/** Looks for clearer copies with Google. They are shown in a window of their own. */
const searchPicture = guard(async (id) => {
  if (!(await ask($("search-picture")))) return;
  if (!working) say(w("searching"));
  try {
    await invoke("search_picture", { id, title: w("searchWindow"), language: document.documentElement.lang });
  } finally {
    if (!working) say(null);
  }
});

const pictureFromFile = guard(async (id) => {
  const file = await dialog.open({ filters: [{ name: w("picture"), extensions: PICTURES }] });
  if (file) await changePicture(id, "better_picture", { file });
});

const changePicture = guard(async (id, command, more) => {
  await saveTyping();
  const page = current.id;
  const { scrollTop } = $("text-side");
  await invoke(command, { id, ...more });
  if (current?.id !== page) return;
  await showPage(page, cursor);
  $("text-side").scrollTop = scrollTop;
});

/** Whether the note about added tashkeel already stands above, in the same paragraph, poem or table. */
function toldAbove(lines, line) {
  const oneBlock = (a, b) =>
    a.role === b.role && (inTable(b) ? a.cell?.table === b.cell.table : b.role === "verse" || !b.starts_paragraph);
  for (let i = lines.indexOf(line); i > 0 && oneBlock(lines[i - 1], lines[i]); i--) {
    if (lines[i - 1].vowelled) return true;
  }
  return false;
}

const inTable = (line) => line?.role === "table" && Boolean(line.cell);

/** The cell a line belongs in. Makes it, and its table, when it is not there yet. */
function cellFor({ cell }, tables, texts) {
  if (!tables.has(cell.table)) {
    const { rtl, widths } = current.page.tables[cell.table];
    const el = document.createElement("div");
    el.className = "grid";
    el.dir = rtl ? "rtl" : "ltr";
    el.style.gridTemplateColumns = widths.map((part) => `minmax(6rem, ${part * widths.length}fr)`).join(" ");
    texts.append(el);
    tables.set(cell.table, { el, cells: new Map() });
  }
  const { el, cells } = tables.get(cell.table);
  const key = `${cell.row},${cell.col}`;
  if (!cells.has(key)) {
    const c = document.createElement("div");
    c.className = "cell";
    c.style.gridArea = `${cell.row + 1} / ${cell.col + 1} / span ${cell.rows} / span ${cell.cols}`;
    el.append(c);
    cells.set(key, c);
  }
  return cells.get(key);
}

/** Tells which footnotes could not be tied to the text. */
async function showNotes() {
  const { id, page } = current;
  const notes = page.lines.filter((l) => l.role === "footnote");
  if (!notes.length) return;
  const untied = await invoke("untied_notes", { id });
  if (current.id !== id) return;
  for (const { id: line } of notes) {
    const hint = field(line)?.parentElement.querySelector(".hint");
    if (hint) hint.textContent = untied.includes(line) ? w("noPlace") : "";
  }
}

/** Tells which verses of the Quran are on the page, and offers to correct them. */
async function showVerses() {
  const { id } = current;
  const found = await invoke("verses", { id });
  if (current?.id !== id) return;
  const { lines } = current.page;
  for (const el of $("lines").querySelectorAll(".quran")) el.replaceChildren();
  for (const first of new Set(found.map((v) => v.lines[0]))) {
    const here = found.filter((v) => v.lines[0] === first);
    const touched = [...new Set(here.flatMap((v) => v.lines))];
    const el = field(lines[first]?.id)?.parentElement.querySelector(".quran");
    if (!el) continue;
    const names = new Set(here.map((v) => w("quran", v.surah, v.first, v.last)));
    el.textContent = [...names].join(w("comma"));
    const button = (label, command) => {
      const b = document.createElement("button");
      b.textContent = w(label);
      b.onclick = guard(async () => {
        await saveTyping();
        await invoke(command, { id, lines: touched });
        const { scrollTop } = $("text-side");
        book = await invoke("book");
        await showPage(id);
        $("text-side").scrollTop = scrollTop;
      });
      el.append(b);
    };
    const changed = touched.filter((i) => !lines[i].reviewed && lines[i].text !== lines[i].ocr_text);
    if (here.some((v) => v.wrong)) button("verseFix", "correct_verses");
    else if (changed.length) {
      el.append(w("comma"), w("verseFixed"));
      button("verseBack", "verses_as_read");
    }
  }
}

/** Tells where the hadiths on the page are found, when the person asked for that. */
async function showHadiths() {
  if (!$("find-hadiths").checked) return;
  const { id } = current;
  let found;
  try {
    found = await invoke("hadiths", { id });
  } catch (e) {
    if (!/^the hadith file/.test(e)) throw e;
    $("hadith-broken").hidden = false;
    return findHadiths(true);
  }
  if (current?.id !== id) return;
  const { lines } = current.page;
  for (const el of $("lines").querySelectorAll(".hadith")) el.replaceChildren();
  for (const one of found) {
    const el = field(lines[one.lines[0]]?.id)?.parentElement.querySelector(".hadith");
    if (!el) continue;
    const sources = one.sources.map((s) => w("hadithSource", s.book, s.number));
    const b = document.createElement("button");
    b.textContent = w("hadithCompare");
    b.onclick = () => compare(one);
    const row = document.createElement("div");
    row.append(sources.join(w("comma")), b);
    el.append(row);
  }
}

/** Shows a hadith as the book on the screen has it, and as its first source does. */
function compare({ lines, sources, words }) {
  $("hadith-title").textContent = w("hadithTitle");
  $("hadith-here").textContent = lines.map((i) => field(current.page.lines[i].id).value).join(" ");
  $("hadith-source").textContent = w("hadithSource", sources[0].book, sources[0].number);
  $("hadith-there").replaceChildren(
    ...words.flatMap(([word, same]) => {
      if (same) return [word, " "];
      const other = document.createElement("mark");
      other.textContent = word;
      return [other, " "];
    }),
  );
  $("hadith").showModal();
}

/** Turns the search for hadiths on or off. The books are fetched the first time. */
const findHadiths = guard(async (on) => {
  const box = $("find-hadiths");
  if (on && !(await invoke("has_hadiths"))) {
    box.checked = false;
    const yes = await ask($("get-hadiths"));
    $("hadith-broken").hidden = true;
    if (!yes) return;
    box.disabled = true;
    try {
      say(w("hadithGetting"), 0, 100);
      await invoke("get_hadiths");
      say(w("hadithReady"));
    } catch (e) {
      say(null);
      throw e;
    } finally {
      box.disabled = false;
    }
    box.checked = true;
  }
  localStorage.setItem("hadiths", box.checked ? "yes" : "");
  if (current) await showPage(current.id, cursor);
});

listen("hadiths", ({ payload }) => say(w("hadithGetting"), payload, 100));

/** Adds tashkeel to some lines, or to the whole page when none are given. */
async function addTashkeel(lines) {
  if (!current) return;
  await saveTyping();
  const { id } = current;
  const line = cursor;
  const { scrollTop } = $("text-side");
  $("tashkeel").disabled = true;
  if (!working) say(null);
  try {
    if (!(await invoke("add_tashkeel", { id, lines }))) return say(w("tashkeelNone"));
  } finally {
    $("tashkeel").disabled = false;
  }
  book = await invoke("book");
  if (current?.id !== id) return;
  await showPage(id, line);
  $("text-side").scrollTop = scrollTop;
}

// ---- formatting

/** The lines of the paragraph a line is in. */
function paragraphOf(id) {
  const { lines } = current.page;
  const here = lines.findIndex((l) => l.id === id);
  const cell = (l) => inTable(l) && [l.cell.table, l.cell.row, l.cell.col].join();
  const starts = (i) =>
    i === 0 || lines[i].starts_paragraph || lines[i].role !== lines[i - 1].role || cell(lines[i]) !== cell(lines[i - 1]);
  let from = here;
  let to = here + 1;
  while (from > 0 && !starts(from)) from--;
  while (to < lines.length && !starts(to)) to++;
  return lines.slice(from, to).map((l) => l.id);
}

/** Shows which lines the formatting is about to change, and how they look now. */
function choose(ids) {
  chosen = ids;
  for (const row of $("lines").querySelectorAll(".line")) {
    row.classList.toggle("chosen", ids.includes(Number(row.querySelector("textarea").dataset.id)));
  }
  const line = current?.page.lines.find((l) => l.id === (cursor ?? ids[0]));
  const first = current?.page.lines.find((l) => l.id === ids[0]);
  for (const el of $("format").querySelectorAll("button, select")) el.disabled = !line;
  const press = (el, on) => el.setAttribute("aria-pressed", String(Boolean(on)));
  $("kind").value = !line ? "" : line.role === "page_number" ? "header" : line.role;
  // Kinds the list does not have are shown as text.
  if (line && $("kind").selectedIndex < 0) $("kind").value = "body";
  if ($("table").hidden === inTable(line)) {
    // The text stays where it is when the buttons for tables come or go, unless they would cover the line.
    const side = $("text-side");
    const tools = side.querySelector(".tools");
    const height = tools.offsetHeight;
    $("table").hidden = !inTable(line);
    side.scrollTop += tools.offsetHeight - height;
    const covered = line && tools.getBoundingClientRect().bottom - field(line.id).getBoundingClientRect().top;
    if (covered > 0) side.scrollTop -= covered;
  }
  if (inTable(line)) {
    const { row, col, rows, cols } = line.cell;
    const table = current.page.tables[line.cell.table];
    const able = {
      merge_next: col + cols < table.widths.length,
      merge_below: row + rows < table.rows,
      split: rows * cols > 1,
    };
    for (const b of $("table").querySelectorAll("button")) b.disabled = able[b.dataset.change] === false;
  }
  press($("bold"), first?.bold);
  press($("starts"), line?.starts_paragraph);
  for (const b of $("format").querySelectorAll("[data-align]")) press(b, first?.align === b.dataset.align);
}

const format = guard(async (change, ids = chosen) => {
  if (!ids.length) return;
  const chosenBefore = chosen;
  await saveTyping();
  await invoke("format_lines", { ids, change });
  const line = cursor;
  const { scrollTop } = $("text-side");
  await showPage(current.id, line);
  // Several paragraphs stay chosen for the next change.
  if (ids === chosenBefore) choose(ids);
  $("text-side").scrollTop = scrollTop;
});

/** Changes the kind of the chosen lines. A table changes as a whole. */
const changeKind = guard(async (role) => {
  const { lines } = current.page;
  const tables = lines.filter((l) => inTable(l) && chosen.includes(l.id)).map((l) => l.cell.table);
  const picked = lines.filter((l) => (chosen.includes(l.id) && !isPicture(l)) || (inTable(l) && tables.includes(l.cell.table)));
  if (role !== "table") return format({ role }, picked.map((l) => l.id));
  try {
    await arrange("new_table", { lines: picked.map((l) => lines.indexOf(l)) });
  } finally {
    choose(chosen);
  }
});

const changeTable = guard(async (change) => {
  const line = current.page.lines.findIndex((l) => l.id === cursor);
  const { cell } = current.page.lines[line];
  await arrange("table", { line, change });
  if (cursor !== null) return;
  // The cell is gone, so the work goes on in the one that took its place, or in the last before it.
  const near = current.page.lines.filter((l) =>
    inTable(l) && l.cell.table === cell.table && l.cell.row <= cell.row && l.cell.col <= cell.col);
  if (near.length) field(near.at(-1).id).focus();
});

async function arrange(command, args) {
  await saveTyping();
  const { id } = current;
  await invoke(command, { id, ...args });
  const { scrollTop } = $("text-side");
  book = await invoke("book");
  await showPage(id, cursor);
  $("text-side").scrollTop = scrollTop;
}

// ---- marking a picture that was not found

let corner = null; // where the box being drawn begins, in parts of the page

function setMarking(on) {
  $("sheet").classList.toggle("marking", on);
  $("mark-picture").setAttribute("aria-pressed", on);
  $("marked")?.remove();
  corner = null;
  if (!working) say(on ? w("markHow") : null);
}

/** Where the mouse is on the page, from 0 to 1 each way. */
function placeOf(e) {
  const sheet = $("sheet").getBoundingClientRect();
  const part = (at, from, size) => Math.min(1, Math.max(0, (at - from) / size));
  return [part(e.clientX, sheet.left, sheet.width), part(e.clientY, sheet.top, sheet.height)];
}

function markedBox(e) {
  const [x, y] = placeOf(e);
  return [Math.min(x, corner[0]), Math.min(y, corner[1]), Math.max(x, corner[0]), Math.max(y, corner[1])];
}

$("mark-picture").onclick = () => setMarking(!$("sheet").classList.contains("marking"));
$("sheet").addEventListener("pointerdown", (e) => {
  if (!$("sheet").classList.contains("marking") || e.button) return;
  e.preventDefault();
  $("sheet").setPointerCapture(e.pointerId);
  corner = placeOf(e);
  const box = document.createElement("div");
  box.id = "marked";
  $("sheet").append(box);
});
$("sheet").addEventListener("pointermove", (e) => {
  if (!corner) return;
  const [x0, y0, x1, y1] = markedBox(e);
  $("marked").style.cssText = `left:${100 * x0}%;top:${100 * y0}%;width:${100 * (x1 - x0)}%;height:${100 * (y1 - y0)}%`;
});
$("sheet").addEventListener("pointerup", guard(async (e) => {
  if (!corner) return;
  const [x0, y0, x1, y1] = markedBox(e);
  const { width, height } = current.page;
  setMarking(false);
  // A mere click marks nothing.
  if ((x1 - x0) * width < 8 || (y1 - y0) * height < 8) return;
  await arrange("new_picture", { corners: [x0 * width, y0 * height, x1 * width, y1 * height] });
  goTo(Math.max(...current.page.lines.map((l) => l.id)));
}));

const turnPage = guard(async () => {
  await saveTyping();
  if (current.page.lines.some((l) => l.reviewed) && !(await ask($("turning")))) return;
  const { id } = current;
  await invoke("turn", { id });
  working = true;
  book = await invoke("book");
  turned++;
  current = null;
  await showPage(id);
});

/** Makes every field as tall as its text. Reads all sizes first, then writes, to stay fast. */
function growAll(fields = [...$("lines").querySelectorAll("textarea")]) {
  for (const f of fields) f.style.height = "auto";
  const tall = fields.map((f) => f.scrollHeight);
  fields.forEach((f, i) => (f.style.height = `${tall[i]}px`));
}

// ---- other choices for a doubtful word

let offered = null; // { id, start, end, word } of the word under the cursor

/** Shows what the doubtful word under the cursor may be instead. */
function showChoices() {
  const f = document.activeElement?.closest?.("#lines textarea");
  const line = f && current?.page.lines.find((l) => l.id === Number(f.dataset.id));
  const place = line && doubtPlaces(line, f.value).find(([a, b]) => a <= f.selectionStart && f.selectionEnd <= b);
  if (!place) {
    offered = null;
    $("choices")?.remove();
    return;
  }
  const [start, end, word] = place;
  if (offered?.id === line.id && offered.start === start && offered.end === end && $("choices")) return;
  offered = { id: line.id, start, end, word };
  const read = f.value.slice(start, end);
  const letters = asRead(line, read);
  const guess = line.guesses.find((g) => letters.includes(asRead(line, g.word)));
  const el = document.createElement("div");
  el.id = "choices";
  el.setAttribute("role", "toolbar");
  el.setAttribute("aria-label", w("choices"));
  const add = (text, label, key) => {
    const button = document.createElement("button");
    button.textContent = label;
    button.title = button.ariaKeyShortcuts = `Alt+${key}`;
    button.dataset.key = key;
    // Keeps the cursor in the text.
    button.onmousedown = (e) => e.preventDefault();
    button.onclick = () => settle(text);
    el.append(button);
    return button;
  };
  (guess?.instead ?? []).forEach((other, i) => (add(letters.replace(asRead(line, guess.word), () => other), other, i + 1).className = "word"));
  add(read, w("asRead"), 0);
  $("choices")?.remove();
  f.parentElement.append(el);
}

/** Puts `text` in place of the word offered, and goes on to the next doubtful one. */
const settle = guard(async (text) => {
  const { id, start, end, word } = offered;
  await saveTyping();
  const line = current.page.lines.find((l) => l.id === id);
  if (line.reviewed) return;
  const f = field(id);
  const now = f.value.slice(0, start) + text + f.value.slice(end);
  await invoke("settle_word", { id, word, text: now });
  line.text = f.value = now;
  line.doubts = line.doubts.filter((d) => d !== word);
  line.reviewed = !line.doubts.length;
  book.pages.find((p) => p.id === current.id).doubts -= 1;
  f.setSelectionRange(start + text.length, start + text.length);
  growAll([f]);
  mark(line, current.page.lines.indexOf(line) + 1);
  showPages();
  showChoices();
  await showNotes();
  await showVerses();
  await showHadiths();
  if (!$("next-doubt").disabled) await nextDoubt();
});

document.addEventListener("selectionchange", showChoices);

let typing = null; // { id, timer } of a change not saved yet

async function saveTyping() {
  if (!typing) return;
  clearTimeout(typing.timer);
  const { id } = typing;
  typing = null;
  const f = field(id);
  if (f) await saveLine(id, f.value);
}

async function saveLine(id, text) {
  const place = current.page.lines.findIndex((l) => l.id === id);
  const line = current.page.lines[place];
  await invoke("edit_line", { id, text });
  const info = book.pages.find((p) => p.id === current.id);
  if (!line.reviewed) info.doubts -= line.doubts.length;
  line.text = text;
  line.reviewed = true;
  showPages();
  if (field(id)) mark(line, place + 1);
  await showNotes();
  await showVerses();
  await showHadiths();
}

$("lines").addEventListener("input", (e) => {
  const f = e.target;
  if (f.value.includes("\n")) f.value = f.value.replace(/\s*\n\s*/g, " ");
  growAll([f]);
  showDoubts(current.page.lines.find((l) => l.id === Number(f.dataset.id)), f);
  if (typing) clearTimeout(typing.timer);
  typing = { id: Number(f.dataset.id), timer: setTimeout(guard(saveTyping), TYPING_PAUSE) };
});

$("lines").addEventListener("focusin", (e) => {
  const id = Number(e.target.dataset.id);
  // Shift adds everything from the line before to this one.
  if (shift && cursor !== null && cursor !== id) {
    const ids = current.page.lines.map((l) => l.id);
    const both = [...paragraphOf(cursor), ...paragraphOf(id), ...chosen].map((i) => ids.indexOf(i));
    cursor = id;
    choose(ids.slice(Math.min(...both), Math.max(...both) + 1));
  } else if (cursor !== id || !chosen.includes(id)) {
    cursor = id;
    choose(paragraphOf(id));
  }
  $("boxes").querySelector(".now")?.classList.remove("now");
  const b = box(e.target.dataset.id);
  b?.classList.add("now");
  b?.scrollIntoView({ block: "center", inline: "nearest" });
});

let shift = false;
for (const kind of ["mousedown", "keydown", "keyup"]) {
  document.addEventListener(kind, (e) => (shift = e.shiftKey && (kind === "mousedown" || e.altKey)), true);
}

$("lines").addEventListener("focusout", guard(saveTyping));

// Enter accepts the line and goes to the next one; the arrows move without accepting.
$("lines").addEventListener("keydown", (e) => {
  const fields = [...$("lines").querySelectorAll("textarea:not([hidden])")];
  const at = fields.indexOf(e.target);
  if (e.key === "Enter" && !e.isComposing) {
    e.preventDefault();
    if (typing) clearTimeout(typing.timer);
    typing = null;
    const saved = guard(saveLine)(Number(e.target.dataset.id), e.target.value);
    if (e.ctrlKey || e.metaKey) saved.then(nextDoubt);
    else fields[at + 1]?.focus();
  } else if (e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
    e.preventDefault();
    fields[at + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
  }
});

/** Goes to a line in the text. A picture cannot take typing, so it is only shown. */
function goTo(id) {
  const f = field(id);
  if (f?.hidden) f.parentElement.scrollIntoView({ block: "center" });
  else f?.focus();
}

$("boxes").addEventListener("click", (e) => goTo(e.target.dataset.id));

/** Goes to the next unsure word after the cursor, on this page or a later one, and selects it. */
const nextDoubt = guard(async () => {
  await saveTyping();
  const here = document.activeElement?.closest?.("#lines textarea");
  const { lines } = current.page;
  const at = here ? lines.findIndex((l) => l.id === Number(here.dataset.id)) : 0;
  const select = (line, places) => {
    const place = places[0];
    if (!place) return false;
    field(line.id).focus();
    field(line.id).setSelectionRange(place[0], place[1]);
    return true;
  };
  const inPage = (from, after) =>
    current.page.lines.slice(from).some((l, i) =>
      select(l, doubtPlaces(l, field(l.id).value).filter(([a]) => i > 0 || a >= after)));
  if (inPage(at, here ? here.selectionEnd : 0)) return;
  const page = book.pages.findIndex((p) => p.id === current.id);
  const next = [...book.pages.slice(page + 1), ...book.pages.slice(0, page + 1)].find((p) => p.doubts);
  if (!next) return;
  if (next.id !== current.id) await showPage(next.id);
  inPage(0, 0);
});

const undo = guard(async () => {
  await saveTyping();
  const last = await invoke("undo");
  if (!last) return;
  if (!working) say(null);
  book = await invoke("book");
  await showPage(last[0], last[1]);
});

// ---- zoom

function showZoom() {
  if (!current) return;
  $("sheet").style.width = zoom === null ? "100%" : `${zoom * current.page.width}px`;
}

function changeZoom(by) {
  zoom = Math.min(4, Math.max(0.1, ($("sheet").clientWidth / current.page.width) * by));
  showZoom();
}

// ---- buttons

$("open").onclick = $("start-review").onclick = openFiles;
$("start-auto").onclick = straightToWord;
$("start-clean").onclick = cleanOnly;
$("stop").onclick = stopCleaning;
$("home").onclick = goHome;
$("open-book").onclick = $("start-book").onclick = openBook;
$("save").onclick = save;
$("undo").onclick = undo;
$("again").onchange = guard(async (e) => {
  const reader = e.target.value;
  // It works like a button that opens a list.
  e.target.value = "";
  await readAgain(reader);
});
$("find-hadiths").onchange = (e) => findHadiths(e.target.checked);
$("tashkeel").onchange = guard(async (e) => {
  const where = e.target.value;
  e.target.value = "";
  // An empty list would mean the whole page.
  if (where === "paragraph" && !chosen.length) return say(w("tashkeelChoose"));
  await addTashkeel(where === "page" ? [] : chosen);
});
$("ai-service").onchange = () => showService();
$("ai-model").oninput = showCost;
$("ai-address").oninput = showKey;
// Enter would press the first button, and lose the key just typed.
for (const input of $("ai").querySelectorAll("input")) {
  input.onkeydown = (e) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    $("ai").querySelector("[value=ok]").focus();
  };
}
$("ai-forget").onclick = guard(async () => {
  await invoke("forget_ai");
  ai.has_key = false;
  $("ai-key").value = "";
  showKey();
});
$("go-on").onclick = () => resume(false);
$("go-offline").onclick = () => resume(true);
$("turn").onclick = turnPage;
$("kind").onchange = (e) => changeKind(e.target.value);
$("bold").onclick = (e) => format({ bold: e.currentTarget.getAttribute("aria-pressed") !== "true" });
$("starts").onclick = (e) => format({ starts: e.currentTarget.getAttribute("aria-pressed") !== "true" }, [cursor]);
for (const b of $("table").querySelectorAll("button")) b.onclick = () => changeTable(b.dataset.change);
for (const b of document.querySelectorAll("#format button, #table button")) b.onmousedown = (e) => e.preventDefault();
for (const b of $("format").querySelectorAll("[data-align]")) {
  b.onclick = () => format({ align: b.getAttribute("aria-pressed") === "true" ? null : b.dataset.align });
}
$("next-doubt").onclick = nextDoubt;
// Keeps the cursor in the text, so the search goes on from there.
$("next-doubt").onmousedown = (e) => e.preventDefault();
$("previous").onclick = () => turn(-1);
$("next").onclick = () => turn(1);
$("larger").onclick = () => changeZoom(1.25);
$("smaller").onclick = () => changeZoom(0.8);
$("fit").onclick = () => {
  zoom = null;
  showZoom();
};
$("problem-close").onclick = () => problem(null);
$("language").onclick = guard(async () => {
  await saveTyping();
  language = language === "ar" ? "en" : "ar";
  localStorage.setItem("language", language);
  showLanguage();
});

document.addEventListener("keydown", (e) => {
  if (e.altKey && !e.ctrlKey && !e.metaKey && /^(Digit|Numpad)\d$/.test(e.code)) {
    const choice = $("choices")?.querySelector(`[data-key="${e.code.slice(-1)}"]`);
    if (choice) {
      e.preventDefault();
      choice.click();
    }
    return;
  }
  if (e.key === "Escape" && $("sheet").classList.contains("marking")) return setMarking(false);
  if (e.key === "F8") {
    e.preventDefault();
    if (current && !$("next-doubt").disabled) nextDoubt();
    return;
  }
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
  const keys = { b: () => current && !$("bold").disabled && $("bold").click(), o: openFiles, s: () => book && save(), z: () => book && !typing && undo() };
  // The key's place is used too, so shortcuts work with an Arabic keyboard.
  const key = keys[e.key.toLowerCase()] ? e.key.toLowerCase() : e.code.replace("Key", "").toLowerCase();
  if (e.key === "PageDown" || e.key === "PageUp") {
    e.preventDefault();
    if (current) turn(e.key === "PageDown" ? 1 : -1);
  } else if (keys[key] && !e.shiftKey && !(key === "z" && typing)) {
    e.preventDefault();
    keys[key]();
  }
});

listen("closing", async () => {
  await guard(saveTyping)();
  await invoke("quit");
});

window.addEventListener("resize", () => growAll());
showLanguage();
// The books may have been deleted since.
if (localStorage.getItem("hadiths")) invoke("has_hadiths").then((has) => ($("find-hadiths").checked = has));
// The window can be reloaded while a book is open.
askForScreenAi.then(() => invoke("book")).then(async () => {
  await showBook(true);
  await showTrouble();
}, () => {});
