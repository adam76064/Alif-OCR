// What a menu of a right click is made of, for every screen that has one.

import type { Component } from "svelte";

/** One thing in a menu. `on` tells of those that can be on, and `one` that only one of them can. */
export type Item = {
  name: string;
  icon?: Component;
  keys?: string;
  off?: boolean;
  on?: boolean;
  one?: boolean;
  bad?: boolean;
  /** Its name is a word of the book, and shown in its letters. */
  ofBook?: boolean;
  items?: (Item | null)[];
  run?: () => void;
};
/** A menu at a place in the window. Without an item there is a line. */
export type Menu = { label: string; items: (Item | null)[]; x: number; y: number; byKey: boolean };

let answered = 0; // when a key opened a menu

/** Whether a key asks for the menu. */
export function asksForMenu(event: KeyboardEvent): boolean {
  if (event.key !== "ContextMenu" && !(event.key === "F10" && event.shiftKey)) return false;
  answered = event.timeStamp;
  return true;
}
/** Whether the system only tells again of a key press that opened a menu already. */
export const toldAgain = (event: MouseEvent) => event.timeStamp - answered < 600;
