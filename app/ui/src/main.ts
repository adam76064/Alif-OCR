import "@fontsource/ibm-plex-sans/latin-400.css";
import "@fontsource/ibm-plex-sans/latin-600.css";
import "@fontsource/ibm-plex-sans-arabic/arabic-400.css";
import "@fontsource/ibm-plex-sans-arabic/arabic-600.css";
import "@fontsource/amiri/latin-400.css";
import "@fontsource/amiri/latin-700.css";
import "@fontsource/amiri/arabic-400.css";
import "@fontsource/amiri/arabic-700.css";
import "@fontsource/noto-naskh-arabic/arabic-400.css";
import "@fontsource/noto-naskh-arabic/arabic-700.css";
import "@fontsource/scheherazade-new/arabic-400.css";
import "@fontsource/scheherazade-new/arabic-700.css";
import "./style.css";
import { mount } from "svelte";
import App from "./App.svelte";
import { loadSettings } from "./app.svelte.ts";

// WebKit on Linux forgets how high each mark stands, so it gets fonts in which no mark moves: tools/level_fonts.py.
if (navigator.userAgent.includes("Linux")) await import("./level/level.css");
// The first thing shown already has the right language and colours.
await loadSettings();
mount(App, { target: document.getElementById("app")! });
