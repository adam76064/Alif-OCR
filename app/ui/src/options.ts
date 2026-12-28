// The settings: what each one is called, and where it stands.

import Crop from "@lucide/svelte/icons/crop";
import FileDown from "@lucide/svelte/icons/file-down";
import Globe from "@lucide/svelte/icons/globe";
import HardDrive from "@lucide/svelte/icons/hard-drive";
import Info from "@lucide/svelte/icons/info";
import Keyboard from "@lucide/svelte/icons/keyboard";
import Palette from "@lucide/svelte/icons/palette";
import ScanText from "@lucide/svelte/icons/scan-text";
import Settings from "@lucide/svelte/icons/settings";
import WandSparkles from "@lucide/svelte/icons/wand-sparkles";
import Users from "@lucide/svelte/icons/users";
import type { Component } from "svelte";
import type { Settings as Values } from "./app.svelte.ts";

/** Values and the keys of their names. */
type Choices = [string | number | boolean, string][];
export type Option = {
  name: string;
  note?: string;
  key?: keyof Values;
  /** One of the steps before reading. */
  step?: keyof Values["steps"];
  /** One of the choices for the files of new books. */
  file?: keyof Values["export"];
  choices?: Choices;
  /** Something of its own that Settings.svelte draws. */
  special?: string;
};
export type Group = { id: string; name: string; icon: Component; note?: string; options: Option[] };

export const FONTS = ["Amiri", "Noto Naskh Arabic", "Scheherazade New", "Traditional Arabic"];

/** The themes of the window, and the accent colours of all but those of high contrast. */
export const THEMES: [string, string][] = [["system", "coloursSystem"], ["light", "coloursLight"], ["dark", "coloursDark"], ["sepia", "coloursSepia"], ["contrast-light", "coloursContrastLight"], ["contrast-dark", "coloursContrastDark"]];
export const ACCENTS: [string, string][] = [["lapis", "accentLapis"], ["emerald", "accentEmerald"], ["burgundy", "accentBurgundy"], ["teal", "accentTeal"], ["plum", "accentPlum"]];

/** Who suggests what a picture shows. */
export const DESCRIBERS: [string, string][] = [["mirage", "describerMirage"], ["arabic", "describerArabic"], ["ai", "describerAi"]];

/** The languages a book can be in. */
export const TONGUES: [string, string][] = [["arabic", "tongueArabic"], ["persian", "tonguePersian"], ["french", "tongueFrench"]];

export const GROUPS: Group[] = [
  { id: "general", name: "general", icon: Settings, options: [
    { key: "language", name: "setLanguage", note: "setLanguageMore", choices: [["ar", "arabic"], ["en", "english"]] },
    { name: "setFolder", special: "folder" },
    { key: "start", name: "setStart", choices: [["library", "library"], ["last", "startLast"]] },
  ] },
  { id: "look", name: "appearance", icon: Palette, options: [
    { key: "colours", name: "setColours", note: "setColoursMore", special: "themes" },
    { key: "accent", name: "setAccent", note: "setAccentMore", special: "accents" },
    { key: "white_paper", name: "setWhitePaper", note: "setWhitePaperMore" },
    { key: "size", name: "setSize", note: "setSizeMore", choices: [[0.9, "small"], [1, "normal"], [1.15, "large"], [1.3, "veryLarge"]] },
    { key: "font", name: "setFont", note: "setFontMore", special: "font" },
    { key: "text_size", name: "setTextSize", choices: [[1.15, "small"], [1.35, "normal"], [1.65, "large"], [2, "veryLarge"]] },
  ] },
  { id: "reading", name: "readingGroup", icon: ScanText, options: [
    { key: "reader", name: "setReader", special: "reader" },
    { key: "tongue", name: "setTongue", note: "setTongueMore", choices: TONGUES },
    { key: "offer", name: "setOffer" },
    { key: "quiet", name: "setQuiet", note: "setQuietMore" },
    { key: "save_battery", name: "setBattery", note: "setBatteryMore" },
  ] },
  { id: "cleaning", name: "cleaningGroup", icon: Crop, options: [
    { step: "split", name: "setSplit", note: "setSteps" },
    { step: "straighten", name: "setStraighten", note: "setSteps" },
    { step: "flatten", name: "flatten", note: "flattenMore" },
    { step: "trim", name: "setTrim", note: "setSteps" },
  ] },
  { id: "help", name: "textHelp", icon: WandSparkles, options: [
    { key: "view", name: "setView", choices: [["side", "viewSide"], ["blocks", "viewBlocks"], ["lines", "viewLines"], ["words", "viewWords"]] },
    { key: "strict", name: "setStrict", note: "setStrictMore", choices: [["few", "strictFew"], ["usual", "strictUsual"], ["many", "strictMany"]] },
    { key: "suggest", name: "setSuggest" },
    { key: "go_on", name: "setGoOn" },
    { key: "verses", name: "setVerses", note: "setVersesMore" },
    { key: "hadiths", name: "setHadiths", note: "setHadithsMore" },
    { key: "describer", name: "setDescriber", note: "setDescriberMore", choices: DESCRIBERS },
  ] },
  { id: "online", name: "online", icon: Globe, note: "onlineNote", options: [
    { key: "lens", name: "lens", note: "lensMore" },
    { key: "ai", name: "aiReader", note: "aiReaderMore" },
    { name: "setAi", note: "setAiMore", special: "ai" },
    { key: "ai_limit", name: "setLimit", choices: [[0, "limitNone"], [1, "$1"], [5, "$5"], [20, "$20"]] },
  ] },
  { id: "team", name: "teamwork", icon: Users, note: "teamworkNote", options: [
    { key: "name", name: "yourName", note: "yourNameMore", special: "text" },
    { key: "help_read", name: "setHelpRead", note: "setHelpReadMore" },
    { key: "relay", name: "setRelay", note: "setRelayMore", special: "text" },
  ] },
  { id: "saving", name: "saving", icon: FileDown, note: "savingNote", options: [
    { key: "file", name: "setFile", special: "file" },
    { file: "same_pages", name: "layout", choices: [[false, "layoutFlow"], [true, "layoutSame"]] },
    { file: "title_page", name: "titlePage", note: "inWordAndEpub" },
    { file: "contents", name: "tableOfContents", note: "contentsMore" },
    { file: "cover", name: "coverPicture", note: "coverMore" },
    { file: "tashkeel", name: "keepTashkeel" },
    { file: "digits", name: "digits", choices: [["printed", "digitsPrinted"], ["arabic", "digitsArabic"], ["latin", "digitsLatin"]] },
  ] },
  { id: "keys", name: "shortcuts", icon: Keyboard, options: [] },
  { id: "storage", name: "storage", icon: HardDrive, options: [] },
  { id: "about", name: "about", icon: Info, options: [
    { key: "updates", name: "setUpdates", note: "setUpdatesMore" },
  ] },
];

export const KEYS: [string, string][] = [
  ["F1", "helpTitle"],
  ["Ctrl K", "keyFind"],
  ["Ctrl N", "keyNew"],
  ["Ctrl O", "openOther"],
  ["Ctrl 1 – 5", "goTo"],
  ["Ctrl ,", "settings"],
  ["F8", "keyDoubt"],
  ["Alt 1 – 9", "keyChoice"],
  ["Alt 0", "keyAsRead"],
  ["Enter", "keyEnter"],
  ["Alt ↑ ↓", "keyLines"],
  ["1 – 3 / Enter", "keySingle"],
  ["Ctrl Enter", "keyBlock"],
  ["Alt PgUp / PgDn", "keyBlocks"],
  ["Ctrl D", "keyDone"],
  ["Ctrl PgUp / PgDn", "keyPages"],
  ["← → Shift Del", "keySheets"],
  ["Ctrl B", "keyBold"],
  ["Ctrl F", "replace"],
  ["Ctrl Z", "undo"],
  ["Ctrl Y", "redo"],
  ["Ctrl S", "keySave"],
  ["Ctrl Alt 0 – 3", "keyStyles"],
  ["Ctrl Alt F", "addNote"],
  ["Ctrl Enter", "addPageBreak"],
  ["Shift F10", "keyMenu"],
  ["Ctrl Shift V", "pastePlain"],
];
