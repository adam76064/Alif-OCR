// Tells of a newer version of the app. The person gets it from the page it is on.

import { invoke } from "@tauri-apps/api/core";
import { app, guard, toast, w } from "./app.svelte.ts";

const DAY = 24 * 60 * 60 * 1000;

/** Whether there is a newer version. If so, the person is told where. */
export async function lookForUpdate(): Promise<boolean> {
  const newer = await invoke<string | null>("look_for_update");
  localStorage.setItem("looked", String(Date.now()));
  if (newer) toast(w("updateThere", newer), guard(() => invoke("open_downloads")), w("updateGet"));
  return Boolean(newer);
}

/** Looks once a day, when the person wants that. Without the internet it says nothing. */
export async function lookDaily() {
  if (app.settings.updates && Date.now() - Number(localStorage.getItem("looked")) > DAY) await lookForUpdate().catch(() => {});
}
