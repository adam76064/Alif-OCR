// The kinds of blocks, and what can be done with a table, by the names of their words.

import { w } from "../app.svelte.ts";

export const KINDS = [["body", "kindBody"], ["heading", "heading"], ["verse", "kindVerse"], ["footnote", "footnote"], ["table", "table"], ["caption", "kindCaption"], ["header", "kindHeader"]] as const;
export const TABLE = [["add_row", "addRow"], ["add_column", "addColumn"], ["remove_row", "removeRow"], ["remove_column", "removeColumn"], ["merge_next", "mergeNext"], ["merge_below", "mergeBelow"], ["split", "splitCells"]] as const;

/** The kind the lists show for a role. Those they do not have are shown as text. */
export const kindOf = (role: string): string => (role === "page_number" ? "header" : KINDS.some(([kind]) => kind === role) ? role : "body");

const NAMES: Record<string, string> = { body: "kindBody", figure: "picture", verse: "kindVerse", page_number: "header", caption: "kindCaption" };
export const nameOf = (role: string): string => w(NAMES[role] ?? role) ?? w("kindBody");
