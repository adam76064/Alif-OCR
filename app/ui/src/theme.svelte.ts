// The theme to show. "Like the computer" follows its dark mode and its high contrast.

import { MediaQuery } from "svelte/reactivity";
import { app } from "./app.svelte.ts";

const dark = new MediaQuery("(prefers-color-scheme: dark)");
const contrast = new MediaQuery("(prefers-contrast: more)");

export function theme(): string {
  const { colours } = app.settings;
  if (colours !== "system") return colours;
  const own = dark.current ? "dark" : "light";
  return contrast.current ? `contrast-${own}` : own;
}
