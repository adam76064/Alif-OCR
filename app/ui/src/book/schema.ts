// The parts a book is made of in the editor. The app keeps and saves the same parts, in crates/alif-core/src/flow.rs.

import { Fragment, Schema, type DOMOutputSpec, type MarkSpec, type Node, type NodeSpec } from "prosemirror-model";

export type PageMark = { id: number; number: number };
export const TITLES = ["heading1", "heading2", "heading3"];
/** The kinds of paragraphs, with the words that name them. */
export const STYLES = [
  ["body", "styleBody"], ["heading1", "styleHeading1"], ["heading2", "styleHeading2"], ["heading3", "styleHeading3"],
  ["quote", "styleQuote"], ["verse", "styleVerse"], ["caption", "styleCaption"], ["note", "styleNote"],
] as const;

/** Marks a block with which a page of the scan begins. */
const begins = (node: Node) => (node.attrs.starts ? { "data-page": String(node.attrs.starts.number) } : {});

const styleOfTag: Record<string, string> = { h1: "heading1", h2: "heading2", h3: "heading3", h4: "heading3", blockquote: "quote", p: "body", li: "body" };
const aligns: Record<string, string> = { start: "start", right: "start", center: "center", end: "end", left: "end", justify: "justify" };

const nodes: Record<string, NodeSpec> = {
  doc: { content: "block+" },
  paragraph: {
    group: "block",
    content: "inline*",
    attrs: { style: { default: "body" }, align: { default: null }, list: { default: null }, starts: { default: null } },
    parseDOM: Object.keys(styleOfTag).map((tag) => ({
      tag,
      getAttrs: (dom) => ({
        style: dom.dataset.style ?? styleOfTag[tag],
        align: aligns[dom.style.textAlign] ?? null,
        list: dom.dataset.list ?? (tag === "li" ? (dom.parentElement?.tagName === "OL" ? "number" : "bullet") : null),
      }),
    })),
    toDOM: (node) => {
      const { style, align, list } = node.attrs;
      const tag = TITLES.includes(style) ? `h${style.at(-1)}` : "p";
      return [tag, { class: `b ${style}`, "data-style": style, dir: "auto", ...(align && { style: `text-align: ${align}` }), ...(list && { "data-list": list }), ...begins(node) }, 0];
    },
  },
  verse: {
    group: "block",
    content: "half half",
    isolating: true,
    attrs: { starts: { default: null } },
    parseDOM: [{ tag: "div.verse" }],
    toDOM: (node) => ["div", { class: "b verse", ...begins(node) }, 0],
  },
  half: { content: "inline*", parseDOM: [{ tag: "div.half" }], toDOM: () => ["div", { class: "half", dir: "auto" }, 0] },
  table: {
    group: "block",
    content: "table_row+",
    tableRole: "table",
    isolating: true,
    attrs: { rtl: { default: true }, widths: { default: [] }, header: { default: false }, starts: { default: null } },
    parseDOM: [{
      tag: "table",
      getAttrs: (dom) => {
        const first = [...((dom as HTMLTableElement).rows[0]?.cells ?? [])];
        return { rtl: dom.dir !== "ltr", header: dom.dataset.header !== undefined || (first.length > 0 && first.every((c) => c.tagName === "TH")) };
      },
    }],
    toDOM: (node) => {
      const cols = node.attrs.widths.map((w: number) => ["col", { style: `width: ${(w * 100).toFixed(1)}%` }]);
      return ["table", { class: "b", dir: node.attrs.rtl ? "rtl" : "ltr", ...(node.attrs.header && { "data-header": "" }), ...begins(node) }, ["colgroup", ...cols], ["tbody", 0]] as DOMOutputSpec;
    },
  },
  table_row: { content: "table_cell*", tableRole: "row", parseDOM: [{ tag: "tr" }], toDOM: () => ["tr", 0] },
  table_cell: {
    content: "paragraph+",
    tableRole: "cell",
    isolating: true,
    attrs: { colspan: { default: 1 }, rowspan: { default: 1 }, colwidth: { default: null } },
    parseDOM: ["td", "th"].map((tag) => ({ tag, getAttrs: (dom) => ({ colspan: Number(dom.getAttribute("colspan")) || 1, rowspan: Number(dom.getAttribute("rowspan")) || 1 }) })),
    toDOM: ({ attrs: { colspan, rowspan } }) => ["td", { colspan, rowspan }, 0],
  },
  picture: {
    group: "block",
    draggable: true,
    attrs: { page: {}, place: {}, better: { default: null }, line: { default: null }, description: { default: null }, width: {}, shape: {}, starts: { default: null } },
    toDOM: (node) => ["figure", { class: "b", ...begins(node) }, ["button", { class: "says", "data-says": saysOf(node.attrs.description), type: "button", tabindex: "-1", contenteditable: "false" }], ["img", { src: pictureAt(node), alt: node.attrs.description?.text ?? "", style: `width: ${node.attrs.width * 100}%; aspect-ratio: ${1 / node.attrs.shape}` }]],
  },
  page_break: { group: "block", parseDOM: [{ tag: "hr" }], toDOM: () => ["hr", { class: "b" }] },
  text: { group: "inline" },
  break: { group: "inline", inline: true, selectable: false, parseDOM: [{ tag: "br" }], toDOM: () => ["br"] },
  /** A page of the scan begins inside a paragraph. */
  page: {
    group: "inline",
    inline: true,
    selectable: false,
    attrs: { id: {}, number: {} },
    toDOM: (node) => ["span", { class: "page", "data-page": String(node.attrs.number) }],
  },
  note: {
    group: "inline",
    inline: true,
    atom: true,
    content: "(text | break)*",
    attrs: { mark: { default: null } },
    parseDOM: [{ tag: "sup.note", getAttrs: (dom) => ({ mark: dom.dataset.mark ?? null }), getContent: (dom, schema) => Fragment.fromJSON(schema, JSON.parse((dom as HTMLElement).dataset.text ?? "[]")) }],
    // Its text goes with it when it is copied. In the book it is shown below the paragraph.
    toDOM: (node) => ["sup", { class: "note", "data-text": JSON.stringify(node.content.toJSON() ?? []), ...(node.attrs.mark && { "data-mark": node.attrs.mark }) }],
  },
};

const marks: Record<string, MarkSpec> = {
  bold: { parseDOM: [{ tag: "strong" }, { tag: "b" }, { style: "font-weight=bold" }], toDOM: () => ["strong", 0] },
  italic: { parseDOM: [{ tag: "em" }, { tag: "i" }, { style: "font-style=italic" }], toDOM: () => ["em", 0] },
  underline: { parseDOM: [{ tag: "u" }], toDOM: () => ["u", 0] },
  color: { attrs: { color: {} }, parseDOM: [{ tag: "span[data-color]", getAttrs: (dom) => ({ color: dom.dataset.color }) }], toDOM: ({ attrs: { color } }) => ["span", { "data-color": color, style: `color: ${color}; --c: ${color}` }, 0] },
  size: { attrs: { size: {} }, parseDOM: [{ tag: "span[data-size]", getAttrs: (dom) => ({ size: Number(dom.dataset.size) }) }], toDOM: ({ attrs: { size } }) => ["span", { "data-size": String(size), style: `font-size: calc(${size}pt * var(--s, 1))` }, 0] },
  font: { attrs: { font: {} }, parseDOM: [{ tag: "span[data-font]", getAttrs: (dom) => ({ font: dom.dataset.font }) }], toDOM: ({ attrs: { font } }) => ["span", { "data-font": font, style: `font-family: ${JSON.stringify(font)}` }, 0] },
};

/** What a picture shows, for people who cannot see it. Decoration needs no words. */
export type Description = { text: string; decoration: boolean };
export const saysOf = (d: Description | null) => (!d ? "none" : d.decoration ? "decoration" : "done");

/** Where the picture of a node is. The screen that shows the book gives it. */
let pictureAt: (node: Node) => string = () => "";
export const findPictures = (find: typeof pictureAt) => void (pictureAt = find);

export const schema = new Schema({ nodes, marks });
