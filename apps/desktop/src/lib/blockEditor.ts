/**
 * A small Notion-style block editor for a stream's context doc.
 *
 * Model: an array of blocks (lib/contextDoc). Typing edits the DOM in place
 * and syncs back; structural changes (split, merge, convert, move) sync,
 * snapshot for undo, change the model, then render again. It is imperative on
 * purpose: contenteditable and React don't share a DOM well, so the React
 * component only mounts it and listens for the markdown it produces.
 */
import { backend } from "../api";
import {
  CALLOUT_EMOJI,
  CODE_LANGUAGES,
  HEADING_TYPES,
  INDENTABLE_TYPES,
  LIST_TYPES,
  LITERAL_TYPES,
  TEXT_TYPES,
  escapeHtml,
  fromMarkdown,
  htmlComments,
  isBlank,
  makeBlock,
  newId,
  plainText,
  toMarkdown,
  type Block,
  type BlockType,
} from "./contextDoc";
import { changedBlocks, sectionBlocks } from "./aiEdits";
import { sectionAt } from "./contextComments";
import { highlightCode } from "./codeHighlight";
import { currentColorScheme } from "./colorScheme";
import { htmlBlockPreview } from "./htmlBlock";
import { emojiFor } from "./emoji";
import { listenForGlobalKeydown } from "./globalKeydown";

interface TypeInfo {
  type: BlockType;
  label: string;
  desc: string;
  ic: string;
  keys: string;
  grp: string;
  /** ⌘⌥ + this digit turns a block into this type. */
  sc?: string;
  /** The markdown that makes this type as you type. */
  md?: string;
}

const TYPES: readonly TypeInfo[] = [
  {
    type: "p",
    label: "Text",
    desc: "Just start writing with plain text.",
    ic: "Aa",
    keys: "text paragraph plain",
    grp: "Basic blocks",
    sc: "0",
  },
  {
    type: "h1",
    label: "Heading 1",
    desc: "Big section heading.",
    ic: "H1",
    keys: "h1 heading title #",
    grp: "Basic blocks",
    sc: "1",
    md: "#",
  },
  {
    type: "h2",
    label: "Heading 2",
    desc: "Medium section heading.",
    ic: "H2",
    keys: "h2 heading subtitle ##",
    grp: "Basic blocks",
    sc: "2",
    md: "##",
  },
  {
    type: "h3",
    label: "Heading 3",
    desc: "Small section heading.",
    ic: "H3",
    keys: "h3 heading ###",
    grp: "Basic blocks",
    sc: "3",
    md: "###",
  },
  {
    type: "h4",
    label: "Heading 4",
    desc: "Smaller heading.",
    ic: "H4",
    keys: "h4 heading ####",
    grp: "Basic blocks",
    md: "####",
  },
  {
    type: "h5",
    label: "Heading 5",
    desc: "Smaller still.",
    ic: "H5",
    keys: "h5 heading #####",
    grp: "Basic blocks",
    md: "#####",
  },
  {
    type: "h6",
    label: "Heading 6",
    desc: "The smallest heading.",
    ic: "H6",
    keys: "h6 heading ######",
    grp: "Basic blocks",
    md: "######",
  },
  {
    type: "todo",
    label: "To-do list",
    desc: "Track tasks with a checklist.",
    ic: "☐",
    keys: "todo to-do checkbox task check acceptance []",
    grp: "Basic blocks",
    sc: "4",
    md: "[]",
  },
  {
    type: "bullet",
    label: "Bulleted list",
    desc: "Create a simple bulleted list.",
    ic: "•",
    keys: "bullet bulleted list ul unordered -",
    grp: "Basic blocks",
    sc: "5",
    md: "-",
  },
  {
    type: "numbered",
    label: "Numbered list",
    desc: "Create a list with numbering.",
    ic: "1.",
    keys: "numbered list ol ordered 1.",
    grp: "Basic blocks",
    sc: "6",
    md: "1.",
  },
  {
    type: "quote",
    label: "Quote",
    desc: "Capture a quote.",
    ic: "❝",
    keys: "quote blockquote citation >",
    grp: "Basic blocks",
    md: ">",
  },
  {
    type: "callout",
    label: "Callout",
    desc: "Make writing stand out.",
    ic: "💡",
    keys: "callout note info warning tip",
    grp: "Basic blocks",
  },
  {
    type: "code",
    label: "Code",
    desc: "Capture a code snippet.",
    ic: "</>",
    keys: "code snippet pre ```",
    grp: "Basic blocks",
    sc: "8",
    md: "```",
  },
  {
    type: "table",
    label: "Table",
    desc: "Rows and columns.",
    ic: "▦",
    keys: "table grid rows columns |",
    grp: "Basic blocks",
  },
  {
    type: "toggle",
    label: "Collapsible",
    desc: "A section that opens and closes.",
    ic: "▸",
    keys: "toggle collapsible details summary expand",
    grp: "Basic blocks",
  },
  {
    type: "math",
    label: "Math",
    desc: "An equation, in TeX.",
    ic: "∑",
    keys: "math equation tex latex katex formula $$",
    grp: "Basic blocks",
    md: "$$",
  },
  {
    type: "footnote",
    label: "Footnote",
    desc: "A note referenced as [^1].",
    ic: "¹",
    keys: "footnote note reference cite",
    grp: "Basic blocks",
  },
  {
    type: "divider",
    label: "Divider",
    desc: "Visually divide blocks.",
    ic: "—",
    keys: "divider hr line separator ---",
    grp: "Basic blocks",
    md: "---",
  },
  {
    type: "image",
    label: "Image",
    desc: "Upload an image or embed one from a link.",
    ic: "🖼",
    keys: "image img picture photo screenshot media",
    grp: "Media",
  },
];
const TYPE_BY: Partial<Record<BlockType, TypeInfo>> = Object.fromEntries(
  TYPES.map((t) => [t.type, t]),
);

/** An empty paragraph's hint. */
const SLASH_HINT = "Type '/' for commands";
/** How long typing pauses before an "Auto" code block's language is found again, or an equation redrawn. */
const REPAINT_AFTER_MS = 300;
const FOCUS_PH: Partial<Record<BlockType, string>> = {
  h1: "Heading 1",
  h2: "Heading 2",
  h3: "Heading 3",
  h4: "Heading 4",
  h5: "Heading 5",
  h6: "Heading 6",
  footnote: "Footnote",
  toggle: "Collapsible section",
  math: "",
  bullet: "List",
  numbered: "List",
  todo: "To-do",
  quote: "Empty quote",
  callout: "Type something…",
  code: "",
};
const MARKDOWN_SHORTCUTS: Record<string, BlockType> = {
  "#": "h1",
  "##": "h2",
  "###": "h3",
  "####": "h4",
  "#####": "h5",
  "######": "h6",
  "-": "bullet",
  "*": "bullet",
  "+": "bullet",
  "1.": "numbered",
  "1)": "numbered",
  "[]": "todo",
  "[ ]": "todo",
  "[x]": "todo",
  ">": "quote",
  '"': "quote",
};
const IMAGE_URL = /^https?:\/\/\S+\.(png|jpe?g|gif|webp|svg)(\?\S*)?$/i;
const IS_MAC = /Mac|iPhone|iPad/.test(navigator.userAgent);
const MOD_LABEL = IS_MAC ? "⌘" : "Ctrl+";

type Focus = { id: string; offset: number | "end" } | "none" | null;
/** The blocks before an edit, each with the HTML comments inside it then. */
type BeforeEdit = readonly { block: Block; inner: readonly string[] }[];

interface Snapshot {
  blocks: Block[];
  focus: Focus;
  sel: string[];
}

interface CaretInfo {
  start: number;
  end: number;
  collapsed: boolean;
  len: number;
}

interface RangeInfo {
  si: number;
  so: number;
  ei: number;
  eo: number;
  collapsed: boolean;
}

interface Anchor {
  left: number;
  top: number;
  bottom: number;
}

interface BlockEditorOptions {
  /** The doc's accessible name. */
  label: string;
  /** The doc as markdown, a moment after each change. */
  onChange: (markdown: string) => void;
  /** Where the doc scrolls, so popovers follow it and drags scroll it. */
  scrollArea?: HTMLElement | null;
  /** The hint an empty doc shows, instead of the one about commands. */
  placeholder?: string;
  /** Upload images and show uploaded ones. Without it, images are embedded by link only. */
  images?: ImageStore;
  /** An https image in raw HTML as an address an `<img>` shows. Without it, they show their alt text. */
  remoteImages?: (url: string) => Promise<string>;
  /**
   * Comment on the selected text. With it, the selection's toolbar has a
   * Comment button; `section` is the heading the text is under.
   */
  onComment?: (quote: string, section: string | null) => void;
  /**
   * The editor is in a dialog: ⌘↩ is left to the dialog's main action, and
   * Escape closes the dialog unless a menu or block selection of the editor's own is open.
   */
  inDialog?: boolean;
}

/** Where uploaded images are kept: the doc links to each by its local path. */
export interface ImageStore {
  /** Pick images and keep a copy of each; their paths in picked order, empty when none were kept. */
  upload: () => Promise<string[]>;
  /** A kept image as an address an `<img>` shows; rejects with the reason it can't. */
  show: (path: string) => Promise<string>;
}

/** Two blocks' hidden comments as one, in order. */
function joinHidden(first: string, second: string): string {
  if (first === "") return second;
  if (second === "") return first;
  return `${first.replace(/\n+$/, "")}${second}`;
}

/**
 * Hidden comments moving to another block, ending on their own line: comments that
 * ended on their block's line would otherwise join the new block's text.
 */
function ownLine(hidden: string): string {
  return hidden === "" || hidden.endsWith("\n") ? hidden : `${hidden.trimEnd()}\n`;
}

/** HTML comments as hidden comments, each on its own line. */
function asHidden(comments: readonly string[]): string {
  return comments.length === 0 ? "" : `\n\n${comments.join("\n")}\n\n`;
}

/** The HTML comments inside a block's text, caption, cells and contents, in order. */
function innerComments(b: Block): string[] {
  const nested = b.body.includes("<!--")
    ? fromMarkdown(b.body).flatMap((n) => [...htmlComments(n.hidden), ...innerComments(n)])
    : [];
  return [b.html, b.cap, ...b.rows.flat()].flatMap(htmlComments).concat(nested);
}

/**
 * Comments that an edit inside one block, which the browser makes itself,
 * deleted with the text around them, go before the block with its hidden
 * ones, as `rehome` does for edits across blocks.
 */
function keepLostComments(b: Block, before: readonly string[]) {
  const left = new Map<string, number>();
  for (const c of innerComments(b)) left.set(c, (left.get(c) ?? 0) + 1);
  const lost = before.filter((c) => {
    const n = left.get(c) ?? 0;
    if (n <= 0) return true;
    left.set(c, n - 1);
    return false;
  });
  if (lost.length > 0) b.hidden = joinHidden(b.hidden, asHidden(lost));
}

function withoutHtmlComments(html: string): string {
  if (!html.includes("<!--")) return html;
  const template = document.createElement("template");
  template.innerHTML = html;
  const walker = document.createTreeWalker(template.content, NodeFilter.SHOW_COMMENT);
  let comment = walker.nextNode();
  while (comment) {
    const next = walker.nextNode();
    comment.parentNode?.removeChild(comment);
    comment = next;
  }
  return template.innerHTML;
}

/**
 * A copy of a block without its hidden comments, inside its text or before it:
 * those stay with the original rather than travel with copies. Code holds
 * comment syntax as escaped text, so it's kept.
 */
function withoutComments(b: Block): Block {
  return {
    ...b,
    hidden: "",
    html: withoutHtmlComments(b.html),
    cap: withoutHtmlComments(b.cap),
    rows: b.rows.map((row) => row.map(withoutHtmlComments)),
    body: b.body.includes("<!--") ? toMarkdown(fromMarkdown(b.body).map(withoutComments)) : b.body,
  };
}

/** Whether an image's address is a local path, which only the image store can show. */
const isLocalImage = (src: string) => src.startsWith("/") && !src.startsWith("//");
const isLinkedImage = (src: string) => /^https?:\/\//i.test(src);

export interface BlockEditor {
  /** Replace the doc, without an undo step. */
  load: (markdown: string) => void;
  /**
   * Replace the doc as one undoable edit. Animated, it writes itself in: the
   * first paragraph streams in word by word and the other blocks drop in.
   */
  replace: (markdown: string, animate: boolean) => Promise<void>;
  /** Add blocks after the doc's own, as one undoable edit; animated, only they write in. A blank doc is replaced. */
  append: (markdown: string, animate: boolean) => Promise<void>;
  /**
   * Show a newer version of the doc, without an undo step. Typing in, the
   * blocks it changed write themselves in, word by word.
   */
  update: (markdown: string, typeIn: boolean) => Promise<void>;
  /** Highlight these sections (by heading; null for the whole doc) as agents' edits. */
  mark: (sections: readonly (string | null)[]) => void;
  /**
   * The elements showing a section's blocks (by heading; null for the whole doc), as drawn now:
   * none while the section is inside a closed collapsible section, and null if the doc has no
   * such section.
   */
  sectionElements: (section: string | null) => HTMLElement[] | null;
  /** Whether the caret or a block selection is in the doc. */
  hasFocus: () => boolean;
  focusStart: () => void;
  /** The doc as markdown, now. */
  markdown: () => string;
  /** Report any edit still waiting for the change debounce, including nested sections. */
  flush: () => void;
  /** Files dragged over the doc at this height on screen: show the gap they'd land in. */
  fileDragOver: (y: number) => void;
  /** Stop showing where dragged files would land. */
  fileDragLeave: () => void;
  /**
   * Files dropped at this height on screen. Call the result with their images' addresses,
   * in order, once they're kept: they're added at the gap they were dropped in.
   */
  fileDrop: (y: number) => (srcs: readonly string[]) => void;
  destroy: () => void;
}

/* ---------- small DOM helpers ---------- */

const sleep = (ms: number) =>
  new Promise<void>((resolve) => {
    window.setTimeout(resolve, ms);
  });
const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

const elementOf = (target: EventTarget | Node | null): Element | null =>
  target instanceof Element ? target : target instanceof Node ? target.parentElement : null;
const closestIn = (target: EventTarget | Node | null, selector: string): HTMLElement | null => {
  const found = elementOf(target)?.closest(selector);
  return found instanceof HTMLElement ? found : null;
};
const isMod = (e: KeyboardEvent | MouseEvent) => e.metaKey || e.ctrlKey;
const selection = (): Selection | null => document.getSelection();
const lineHeightOf = (el: Element) => Number.parseFloat(getComputedStyle(el).lineHeight) || 24;

/**
 * contenteditable's own editing commands keep the browser's undo, spelling,
 * and IME behavior, and have no replacement API.
 */
function exec(command: string, value?: string): void {
  // eslint-disable-next-line @typescript-eslint/no-deprecated -- contenteditable editing has no replacement
  document.execCommand(command, false, value);
}
function commandState(command: string): boolean {
  // eslint-disable-next-line @typescript-eslint/no-deprecated -- contenteditable editing has no replacement
  return document.queryCommandState(command);
}
/** Whether WebKit has `caretPositionFromPoint`; versions before Safari 18.4 don't. */
const hasCaretPosition = () => "caretPositionFromPoint" in document;
function caretRangeAt(x: number, y: number): Range | null {
  if (!hasCaretPosition())
    // eslint-disable-next-line @typescript-eslint/no-deprecated -- the only option on older WebKit
    return document.caretRangeFromPoint(x, y);
  const position = document.caretPositionFromPoint(x, y);
  if (position === null) return null;
  const range = document.createRange();
  range.setStart(position.offsetNode, position.offset);
  range.collapse(true);
  return range;
}

/** A code block's label: its language, or what "Auto" detected. */
function langLabel(lang: string, detected: string | null): string {
  if (lang && lang !== "Auto") return lang;
  return detected === null ? "Auto" : `Auto · ${detected}`;
}

function roman(n: number): string {
  const numerals: [number, string][] = [
    [10, "x"],
    [9, "ix"],
    [5, "v"],
    [4, "iv"],
    [1, "i"],
  ];
  let out = "";
  let rest = n;
  for (const [value, symbol] of numerals) {
    while (rest >= value) {
      out += symbol;
      rest -= value;
    }
  }
  return out;
}

/**
 * A code block's text, however the browser laid it out: text as is, and a
 * line break for each <br> or line element (WebKit wraps pasted lines in
 * divs), so lines never double up.
 */
function codeText(node: Node): string {
  let out = "";
  node.childNodes.forEach((n) => {
    if (n.nodeType === Node.TEXT_NODE) out += n.textContent ?? "";
    else if (n instanceof Element) {
      if (n.tagName === "BR") out += "\n";
      else if (n.tagName === "DIV" || n.tagName === "P")
        out += (out && !out.endsWith("\n") ? "\n" : "") + codeText(n);
      else out += codeText(n);
    }
  });
  return out;
}

function hasComment(node: Node): boolean {
  return document.createTreeWalker(node, NodeFilter.SHOW_COMMENT).nextNode() !== null;
}

/** Keep only the editor's inline tags: b, i, u, s, code, mark, a (web links), br. */
function clean(html: string): string {
  const d = document.createElement("template");
  d.innerHTML = html;
  const allow: Record<string, string> = {
    B: "b",
    STRONG: "b",
    I: "i",
    EM: "i",
    U: "u",
    S: "s",
    STRIKE: "s",
    CODE: "code",
    MARK: "mark",
    A: "a",
    BR: "br",
    SUP: "sup",
    VAR: "var",
  };
  [...d.content.querySelectorAll("*")].reverse().forEach((el) => {
    const tag = allow[el.tagName];
    if (tag === undefined) {
      el.replaceWith(...el.childNodes);
      return;
    }
    if (tag !== el.tagName.toLowerCase()) {
      const n = d.content.ownerDocument.createElement(tag);
      n.append(...el.childNodes);
      el.replaceWith(n);
      return;
    }
    [...el.attributes].forEach((at) => {
      if (!(tag === "a" && /^(href|target|rel)$/.test(at.name))) el.removeAttribute(at.name);
    });
    if (tag === "a" && !/^(https?:|mailto:)/.test(el.getAttribute("href") ?? ""))
      el.replaceWith(...el.childNodes);
  });
  // Hidden HTML comments have no text but are content: they save with the block.
  d.content.querySelectorAll("b,i,u,s,code,mark,a,sup,var").forEach((el) => {
    if (!el.textContent && !el.querySelector("br") && !hasComment(el)) el.remove();
  });
  if (!d.content.textContent && !hasComment(d.content)) return "";
  return d.innerHTML.replace(/\u200b/g, "").replace(/<br>$/, "");
}

const INLINE_TAGS: Record<string, string> = {
  B: "b",
  STRONG: "b",
  I: "i",
  EM: "i",
  U: "u",
  S: "s",
  STRIKE: "s",
  DEL: "s",
  CODE: "code",
  MARK: "mark",
  A: "a",
  SUP: "sup",
  VAR: "var",
};

/** Pasted rich text's inline formatting, as the editor's tags. */
function sanitizeInline(node: ParentNode): string {
  let h = "";
  node.childNodes.forEach((n) => {
    if (n.nodeType === Node.TEXT_NODE) {
      h += escapeHtml((n.textContent ?? "").replace(/\s+/g, " "));
      return;
    }
    if (!(n instanceof Element)) return;
    if (n.tagName === "BR") {
      h += "<br>";
      return;
    }
    const tag = INLINE_TAGS[n.tagName];
    const inner = sanitizeInline(n);
    const style = n.getAttribute("style") ?? "";
    if (tag === "b" && /font-weight:\s*(normal|400)/.test(style)) {
      h += inner;
      return;
    }
    if (tag === "a") {
      const href = n.getAttribute("href") ?? "";
      h += /^(https?:|mailto:)/.test(href)
        ? `<a href="${escapeHtml(href)}" target="_blank" rel="noopener">${inner}</a>`
        : inner;
      return;
    }
    if (tag !== undefined) {
      h += `<${tag}>${inner}</${tag}>`;
      return;
    }
    if (/font-weight:\s*(bold|[6-9]00)/.test(style)) h += `<b>${inner}</b>`;
    else if (/font-style:\s*italic/.test(style)) h += `<i>${inner}</i>`;
    else h += inner;
  });
  return h;
}

const HEADING_OF = ["h1", "h2", "h3", "h4", "h5", "h6"] as const;

/** A pasted HTML table's cells, the first row as its header. */
function tableFromHtml(table: Element): Block {
  const rows = [...table.querySelectorAll("tr")].map((tr) =>
    [...tr.querySelectorAll("th,td")].map((cell) => sanitizeInline(cell).trim()),
  );
  const width = Math.max(1, ...rows.map((r) => r.length));
  return makeBlock("table", "", {
    rows: rows.map((r) => Array.from({ length: width }, (_, k) => r[k] ?? "")),
    align: Array.from({ length: width }, () => null),
  });
}

const BLOCK_TAGS =
  /^(P|DIV|H[1-6]|UL|OL|LI|BLOCKQUOTE|PRE|HR|IMG|TABLE|SECTION|ARTICLE|HEADER|FOOTER|FIGURE)$/;

/** Pasted rich text as blocks. */
function fromHtml(html: string): Block[] {
  const template = document.createElement("template");
  template.innerHTML = html;
  const doc = template.content.ownerDocument;
  const out: Block[] = [];
  const walk = (nodes: Iterable<ChildNode>, lvl: number, listType: BlockType | null) => {
    let buf: HTMLDivElement | null = null;
    const flush = () => {
      if (buf?.textContent.trim()) out.push(makeBlock("p", sanitizeInline(buf).trim()));
      buf = null;
    };
    for (const n of nodes) {
      if (n instanceof Element && BLOCK_TAGS.test(n.tagName)) {
        flush();
        const tag = n.tagName;
        if (/^H[1-6]$/.test(tag)) {
          const level = Math.min(6, Number(tag[1]));
          out.push(makeBlock(HEADING_OF[level - 1] ?? "h6", sanitizeInline(n).trim()));
        } else if (tag === "UL" || tag === "OL")
          walk(n.childNodes, listType ? lvl + 1 : lvl, tag === "OL" ? "numbered" : "bullet");
        else if (tag === "LI") {
          const box = n.querySelector(":scope > input[type=checkbox]");
          const nested = [...n.children].filter((c) => c.tagName === "UL" || c.tagName === "OL");
          const shallow = doc.createElement("div");
          shallow.append(...[...n.childNodes].map((child) => child.cloneNode(true)));
          shallow.querySelectorAll(":scope > ul, :scope > ol").forEach((x) => {
            x.remove();
          });
          const dataLevel = n.getAttribute("data-lvl");
          out.push(
            makeBlock(box ? "todo" : (listType ?? "bullet"), sanitizeInline(shallow).trim(), {
              lvl: Math.min(5, dataLevel === null ? lvl : Number(dataLevel)),
              checked: box instanceof HTMLInputElement ? box.checked : false,
            }),
          );
          nested.forEach((x) => {
            walk([x], lvl, listType);
          });
        } else if (tag === "BLOCKQUOTE") {
          const t = sanitizeInline(n).trim();
          if (t) out.push(makeBlock("quote", t));
        } else if (tag === "PRE")
          out.push(makeBlock("code", escapeHtml(n.textContent.replace(/\n$/, ""))));
        else if (tag === "HR") out.push(makeBlock("divider"));
        else if (tag === "TABLE") out.push(tableFromHtml(n));
        else if (tag === "IMG") {
          const src = n.getAttribute("src") ?? "";
          if (isLinkedImage(src))
            out.push(makeBlock("image", "", { src, cap: escapeHtml(n.getAttribute("alt") ?? "") }));
        } else if (
          [...n.childNodes].some((c) => c instanceof Element && BLOCK_TAGS.test(c.tagName))
        )
          walk(n.childNodes, lvl, listType);
        else {
          const t = sanitizeInline(n).trim();
          if (t) out.push(makeBlock("p", t));
        }
      } else {
        buf ??= doc.createElement("div");
        buf.appendChild(n.cloneNode(true));
      }
    }
    flush();
  };
  walk(template.content.childNodes, 0, null);
  return out;
}

/** Pasted plain text as blocks, reading markdown. Unlike loading, blank text is no blocks. */
const fromText = (text: string): Block[] => (text.trim() === "" ? [] : fromMarkdown(text));

function pasteBlocks(text: string, html: string, preferHtml: boolean): Block[] {
  if (!preferHtml) return fromText(text);
  // Clipboard HTML shows linked images as links and uploaded images as captions.
  if (text.includes("![")) {
    const markdown = fromText(text);
    if (markdown.some((block) => block.type === "image")) return markdown;
  }
  return fromHtml(html);
}

const TABLE_ACTION: Record<string, string> = {
  "row+": "Add a row below",
  "col+": "Add a column to the right",
  "row-": "Remove this row",
  "col-": "Remove this column",
  "al-left": "Align this column left",
  "al-center": "Center this column",
  "al-right": "Align this column right",
};

type Katex = typeof import("katex").default;
let katexLoad: Promise<Katex> | null = null;
/** KaTeX and its styles, loaded the first time the doc shows math. */
function loadKatex(): Promise<Katex> {
  katexLoad ??= Promise.all([import("katex"), import("katex/dist/katex.min.css")]).then(
    ([module]) => module.default,
  );
  return katexLoad;
}

/* ---------- the editor ---------- */

export function createBlockEditor(
  host: HTMLElement,
  markdown: string,
  options: BlockEditorOptions,
): BlockEditor {
  const parse = (md: string): Block[] => fromMarkdown(md);
  let blocks: Block[] = parse(markdown);
  // True while a replaced doc writes itself in.
  let writing = false;
  // Counts loads, so typing in stops when a newer doc replaces the one it types.
  let generation = 0;
  // The sections agents' edits are in, and their blocks, highlighted.
  let marked: readonly (string | null)[] = [];
  let markedIds = new Set<string>();
  const remark = () => {
    const found = sectionBlocks(blocks, marked);
    markedIds = new Set(blocks.flatMap((b, i) => (found.has(i) ? [b.id] : [])));
  };
  // The marked sections collapsible sections' editors highlight: the whole doc, and those not
  // found at the top level, as `sectionElements` looks for them.
  const nestedMarks = () =>
    marked.filter((section) => section === null || sectionBlocks(blocks, [section]).size === 0);
  // Collapsible sections' contents: an editor each, mounted after every render.
  const nested = new Map<string, BlockEditor>();
  // The table cell last focused, so the table's toolbar knows where to act.
  let cellFocus: { id: string; r: number; c: number } | null = null;
  let hist: Snapshot[] = [];
  let fut: Snapshot[] = [];
  let burst: number | null = null;
  let selected = new Set<string>();
  let slash: {
    id: string;
    start: number;
    q: string;
    on: number;
    list: readonly TypeInfo[];
    misses: number;
    el: HTMLElement;
  } | null = null;
  let menu: HTMLElement | null = null;
  let fmt: HTMLElement | null = null;
  let hover: string | null = null;
  let dragging = false;
  let preSel: HTMLElement | null = null;
  let changeTimer: number | undefined;
  let dropLine: HTMLElement | null = null;
  // Uploaded images' paths, and what shows each.
  const shownImages = new Map<string, string>();
  // Raw HTML's https images, by address, as they show.
  const remoteShown = new Map<string, Promise<string>>();
  const cleanups: (() => void)[] = [];

  host.style.position = "relative";
  const root = document.createElement("div");
  root.className = "ed";
  root.contentEditable = "true";
  root.spellcheck = true;
  root.setAttribute("role", "textbox");
  root.setAttribute("aria-multiline", "true");
  root.setAttribute("aria-label", options.label);
  host.appendChild(root);

  const idx = (id: string) => blocks.findIndex((b) => b.id === id);
  const byId = (id: string) => blocks.find((b) => b.id === id);
  const at = (i: number): Block | undefined => blocks[i];
  // Each block's element and the markup it was built from. A render keeps
  // the element of a block whose markup hasn't changed.
  const built = new Map<string, { el: HTMLElement; html: string }>();
  // The language "Auto" last found for each code block. Typing highlights with
  // it, and looks again once typing pauses.
  const guessed = new Map<string, string | null>();
  const repaint = new Set<string>();
  let repaintTimer: number | undefined;
  const blkEl = (id: string): HTMLElement | null => {
    const el = built.get(id)?.el;
    return el?.parentNode === root ? el : root.querySelector<HTMLElement>(`.blk[data-id="${id}"]`);
  };
  const ceOf = (id: string) =>
    blkEl(id)?.querySelector<HTMLElement>(":scope > .row-in > .ce") ?? null;
  const blockOf = (node: EventTarget | Node | null): Block | null => {
    const el = closestIn(node, ".blk");
    if (!el || !root.contains(el) || foreign(el)) return null;
    return byId(el.dataset["id"] ?? "") ?? null;
  };
  const isEmpty = (b: Block) => TEXT_TYPES.has(b.type) && !plainText(b.html).trim();
  const isHeading = (b: Block) => HEADING_TYPES.has(b.type);
  const isLiteral = (b: Block) => LITERAL_TYPES.has(b.type);
  /** Whether an event or node belongs to a collapsible section's own editor, not this one. */
  const foreign = (target: EventTarget | Node | null) => {
    const ed = closestIn(target, ".ed");
    return ed !== null && ed !== root;
  };

  /* ---------- rendering ---------- */
  function blockClass(b: Block): string {
    return [
      "blk",
      `t-${b.type}`,
      b.checked && "done",
      selected.has(b.id) && "sel",
      markedIds.has(b.id) && "ai-mark",
    ]
      .filter(Boolean)
      .join(" ");
  }
  function blockHtml(b: Block): string {
    const cls = blockClass(b);
    const indent =
      INDENTABLE_TYPES.has(b.type) && b.lvl ? ` style="margin-left:${b.lvl * 24}px"` : "";
    const head = `<div class="${cls}" data-id="${b.id}" data-lvl="${b.lvl}"${indent}${TEXT_TYPES.has(b.type) ? "" : ' contenteditable="false"'}>`;
    if (b.type === "divider") return `${head}<hr></div>`;
    if (b.type === "image") {
      if (!b.src)
        return `${head}<div class="imgph" data-ed="imgpick" role="button" tabindex="0"><span class="imgph-icon">🖼</span><span>Add an image</span><span class="imgph-hint">${options.images ? "Upload a file or embed a link" : "Embed a link, or paste one"}</span></div></div>`;
      const full = b.width >= 100;
      const local = isLocalImage(b.src);
      const src = local ? (shownImages.get(b.src) ?? "") : b.src;
      const image = isLinkedImage(b.src)
        ? `<button type="button" class="prose-link" data-ed="imgopen" title="${escapeHtml(b.src)}">Open image</button>`
        : local || src.startsWith("data:image/")
          ? `<img${src ? ` src="${escapeHtml(src)}"` : ""}${local ? ` data-local="${escapeHtml(b.src)}"` : ""} alt="${escapeHtml(plainText(b.cap))}" draggable="false" data-ed="imgsel">`
          : "Image unavailable";
      return `${head}<figure class="fig" style="width:${b.width}%">
        ${image}
        <span class="rz l" data-ed="rz" data-side="l" aria-hidden="true"></span><span class="rz r" data-ed="rz" data-side="r" aria-hidden="true"></span>
        <span class="imgbar"><button type="button" data-ed="imgfull" title="${full ? "Shrink" : "Full width"}">${full ? "⇥⇤" : "↔"}</button><button type="button" data-ed="imgreplace">Replace</button><button type="button" data-ed="imgdel" title="Delete image">✕</button></span>
        <figcaption class="cap" contenteditable="true" data-ed="cap">${b.cap}</figcaption></figure></div>`;
    }
    if (b.type === "table") return `${head}${tableHtml(b)}</div>`;
    if (b.type === "html")
      return `${head}<div class="raw-html">${htmlBlockPreview(b.body, currentColorScheme(), options.remoteImages !== undefined)}</div></div>`;
    let pre = "";
    let post = "";
    if (b.type === "footnote")
      pre = `<span class="fn-label" contenteditable="false" title="Referenced as [^${escapeHtml(b.fn)}]">${escapeHtml(b.fn)}</span>`;
    if (b.type === "toggle") {
      pre = `<button type="button" class="tg" contenteditable="false" data-ed="toggle" aria-expanded="${String(b.open)}" aria-label="${b.open ? "Close" : "Open"} section"><svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M6 4l5 4-5 4z"/></svg></button>`;
      if (b.open) post = `<div class="tg-body" contenteditable="false" data-body="${b.id}"></div>`;
    }
    if (b.type === "math") {
      pre = `<span class="lang" contenteditable="false">TeX</span>`;
      post = `<div class="math-out" contenteditable="false" aria-label="Rendered equation"></div>`;
    }
    if (b.type === "bullet" || b.type === "numbered")
      pre = `<span class="mk" contenteditable="false"></span>`;
    if (b.type === "todo")
      pre = `<span class="mk" contenteditable="false"><button type="button" class="chkbx" data-ed="check" role="checkbox" aria-checked="${String(b.checked)}" aria-label="Done"></button></span>`;
    if (b.type === "callout")
      pre = `<span class="emo" contenteditable="false" data-ed="emoji" title="Change icon">${b.emoji || "💡"}</span>`;
    if (b.type === "code") {
      const lit = highlightCode(plainText(b.html), b.lang || "Auto");
      guessed.set(b.id, lit.detected);
      pre = `<span class="lang" contenteditable="false" data-ed="lang" title="Change language">${escapeHtml(langLabel(b.lang, lit.detected))}</span><pre class="hl" contenteditable="false" aria-hidden="true">${lit.html}\n</pre>`;
    }
    const role = isHeading(b) ? ` role="heading" aria-level="${b.type.slice(1)}"` : "";
    return `${head}<div class="row-in">${pre}<div class="ce" spellcheck="${String(!isLiteral(b))}"${role}>${b.html}</div></div>${post}</div>`;
  }
  function tableHtml(b: Block): string {
    const width = Math.max(1, ...b.rows.map((r) => r.length));
    const body = b.rows
      .map((row, r) => {
        const tag = r === 0 ? "th" : "td";
        const cells = Array.from({ length: width }, (_, c) => {
          const align = b.align[c];
          const style = align ? ` style="text-align:${align}"` : "";
          return `<${tag} class="cell" contenteditable="true" data-r="${r}" data-c="${c}"${style}>${row[c] ?? ""}</${tag}>`;
        }).join("");
        return `<tr>${cells}</tr>`;
      })
      .join("");
    const bar = [
      ["row+", "+ Row"],
      ["col+", "+ Column"],
      ["row-", "− Row"],
      ["col-", "− Column"],
      ["al-left", "⇤"],
      ["al-center", "↔"],
      ["al-right", "⇥"],
    ]
      .map(
        ([k, label]) =>
          `<button type="button" data-ed="${k ?? ""}" title="${TABLE_ACTION[k ?? ""] ?? ""}">${label ?? ""}</button>`,
      )
      .join("");
    return `<div class="tbl-wrap"><table class="tbl"><tbody>${body}</tbody></table></div><div class="tbar" contenteditable="false">${bar}</div>`;
  }
  /**
   * Draw the blocks. Blocks whose markup is unchanged keep their elements, so
   * their highlighting, equations, images and open sections aren't redone.
   */
  function render(focus?: Focus) {
    remark();
    const list = blocks.map((b) => {
      const html = blockHtml(b);
      const prev = built.get(b.id);
      const kept = prev?.html === html && prev.el.parentNode === root ? prev.el : null;
      return { b, html, el: kept };
    });
    const kept = new Set(list.flatMap((x) => (x.el ? [x.b.id] : [])));
    nested.forEach((inner, id) => {
      if (kept.has(id)) return;
      const b = byId(id);
      if (b) b.body = inner.markdown();
      inner.destroy();
      nested.delete(id);
    });
    const fresh = list.filter((x) => x.el === null);
    const template = document.createElement("template");
    template.innerHTML = fresh.map((x) => x.html).join("");
    const made = [...template.content.children];
    fresh.forEach((x, i) => {
      const el = made[i];
      x.el = el instanceof HTMLElement ? el : document.createElement("div");
    });
    const els = list.flatMap((x) => (x.el ? [x.el] : []));
    const wanted = new Set<Node>(els);
    [...root.childNodes].forEach((n) => {
      if (!wanted.has(n)) n.remove();
    });
    let cursor = root.firstChild;
    els.forEach((el) => {
      if (cursor === el) cursor = el.nextSibling;
      else root.insertBefore(el, cursor);
    });
    built.clear();
    list.forEach(({ b, html, el }) => {
      if (!el) return;
      built.set(b.id, { el, html });
      if (kept.has(b.id)) {
        // Drop leftovers like a drag's dimming; the caret's block stays marked.
        const cls = blockClass(b) + (el.classList.contains("cur") ? " cur" : "");
        if (el.className !== cls) el.className = cls;
        return;
      }
      if (b.type === "toggle") mountNested(el, b);
      if (b.type === "math") paintMath(b);
      if (b.type === "image") paintImage(b);
      if (b.type === "html") paintRemoteImages(el);
    });
    decorate();
    root.classList.toggle("blocksel", selected.size > 0);
    if (focus) placeFocus(focus);
  }
  function decorate() {
    const counts: number[] = [];
    blocks.forEach((b) => {
      const level = b.lvl;
      if (b.type === "numbered") {
        counts.length = level + 1;
        const n = (counts[level] ?? 0) + 1;
        counts[level] = n;
        const marker = blkEl(b.id)?.querySelector<HTMLElement>(".mk");
        const label =
          level % 3 === 1
            ? String.fromCharCode(96 + ((n - 1) % 26) + 1)
            : level % 3 === 2
              ? roman(n)
              : String(n);
        if (marker && marker.dataset["n"] !== label) marker.dataset["n"] = label;
      } else counts.length = Math.min(counts.length, level);
    });
    placeholders();
  }
  function placeholders() {
    // A doc with nothing in it shows its hint without focus; otherwise only the focused block does.
    const lone = blocks.length === 1;
    blocks.forEach((b) => {
      const ce = ceOf(b.id);
      if (!ce) return;
      const hint = b.type === "p" ? (options.placeholder ?? SLASH_HINT) : (FOCUS_PH[b.type] ?? "");
      const ph = isHeading(b) || (lone && b.type === "p") ? hint : "";
      if (ce.dataset["fph"] !== hint) ce.dataset["fph"] = hint;
      if (ce.dataset["ph"] !== ph) ce.dataset["ph"] = ph;
    });
  }
  function selClasses() {
    root.querySelectorAll<HTMLElement>(".blk").forEach((el) => {
      el.classList.toggle("sel", selected.has(el.dataset["id"] ?? ""));
    });
    const was = root.classList.contains("blocksel");
    root.classList.toggle("blocksel", selected.size > 0);
    if (selected.size && document.activeElement === root) holdRange();
    else if (was && !selected.size) {
      const s = selection();
      if (s?.rangeCount) {
        const r = s.getRangeAt(0);
        if (r.startContainer === root && r.endContainer === root) s.removeAllRanges();
      }
    }
  }

  /* ---------- sync + history ---------- */
  /** What of a block typing changes on screen before the block hears of it. */
  const typed = (b: Block) =>
    b.type === "image" ? b.cap : b.type === "table" ? b.rows.flat().join("\u0000") : b.html;
  /**
   * The block's element now shows what was typed, not the markup it was built
   * from: the next render builds it again, so undoing the typing shows.
   */
  function stale(id: string) {
    const entry = built.get(id);
    if (entry) entry.html = "";
  }
  function syncOne(b: Block) {
    const before = typed(b);
    syncFromScreen(b);
    if (typed(b) !== before) stale(b.id);
  }
  function syncFromScreen(b: Block) {
    // While the doc writes itself in, the screen shows partial text; the blocks already hold it all.
    if (writing) return;
    const el = blkEl(b.id);
    if (!el) return;
    if (b.type === "image") {
      const cap = el.querySelector(".cap");
      if (cap) b.cap = clean(cap.innerHTML);
      return;
    }
    if (b.type === "table") {
      el.querySelectorAll("tr").forEach((tr, r) => {
        tr.querySelectorAll<HTMLElement>(".cell").forEach((cell, c) => {
          const row = b.rows[r];
          if (row) row[c] = clean(cell.innerHTML);
        });
      });
      return;
    }
    if (b.type === "toggle") {
      const inner = nested.get(b.id);
      if (inner) b.body = inner.markdown();
    }
    const ce = el.querySelector<HTMLElement>(":scope > .row-in > .ce");
    if (!ce) return;
    b.html = isLiteral(b)
      ? escapeHtml(
          codeText(ce)
            .replace(/\u200b/g, "")
            .replace(/\n$/, ""),
        )
      : clean(ce.innerHTML);
  }
  /**
   * Repaint a code block's highlighting under its text, and its language label.
   * While typing, an "Auto" block keeps the language it was last found to be;
   * `guess` looks again.
   */
  function paintCode(b: Block, guess = false) {
    if (b.type !== "code") return;
    const el = blkEl(b.id);
    const hl = el?.querySelector(".hl");
    if (!el || !hl) return;
    const text = plainText(b.html);
    const lang = b.lang || "Auto";
    const last = lang === "Auto" && !guess ? guessed.get(b.id) : undefined;
    const lit =
      last === undefined
        ? highlightCode(text, lang)
        : { html: highlightCode(text, last ?? "Plain text").html, detected: last };
    if (lang === "Auto") guessed.set(b.id, lit.detected);
    hl.innerHTML = `${lit.html}\n`;
    const label = el.querySelector(".lang");
    if (label) label.textContent = langLabel(b.lang, lit.detected);
    if (last !== undefined) repaintSoon(b);
  }
  /** Look again at an "Auto" block's language, or redraw an equation, once typing pauses. */
  function repaintSoon(b: Block) {
    repaint.add(b.id);
    window.clearTimeout(repaintTimer);
    repaintTimer = window.setTimeout(() => {
      repaint.forEach((id) => {
        const r = byId(id);
        if (r?.type === "code") paintCode(r, true);
        if (r?.type === "math") paintMath(r);
      });
      repaint.clear();
    }, REPAINT_AFTER_MS);
  }
  /** Render a math block's TeX below it, with KaTeX loaded the first time it's needed. */
  function paintMath(b: Block) {
    const out = blkEl(b.id)?.querySelector<HTMLElement>(".math-out");
    if (!out) return;
    const tex = plainText(b.html).trim();
    if (tex === "") {
      out.textContent = "";
      return;
    }
    void loadKatex().then((katex) => {
      katex.render(tex, out, { displayMode: true, throwOnError: false });
    });
  }
  /** Fetch an uploaded image the first time it shows; a failure shows on the image. */
  function paintImage(b: Block) {
    const path = b.src;
    if (!isLocalImage(path) || shownImages.has(path)) return;
    const images = (paint: (img: HTMLImageElement) => void) => {
      root.querySelectorAll<HTMLImageElement>("img[data-local]").forEach((img) => {
        if (img.dataset["local"] === path) paint(img);
      });
    };
    if (!options.images) return;
    options.images.show(path).then(
      (url) => {
        shownImages.set(path, url);
        images((img) => {
          img.src = url;
        });
      },
      (error: unknown) => {
        const reason = error instanceof Error ? error.message : "The image couldn't be shown";
        images((img) => {
          img.alt = `${path}: ${reason}`;
          img.title = reason;
        });
      },
    );
  }
  function paintRemoteImages(el: HTMLElement) {
    const load = options.remoteImages;
    if (!load) return;
    el.querySelectorAll<HTMLImageElement>("img[data-remote]").forEach((img) => {
      const url = img.dataset["remote"] ?? "";
      let shown = remoteShown.get(url);
      if (!shown) {
        shown = load(url);
        remoteShown.set(url, shown);
      }
      shown.then(
        (src) => {
          img.src = src;
        },
        (error: unknown) => {
          img.title = error instanceof Error ? error.message : "The image couldn't be shown";
        },
      );
    });
  }
  function mountNested(el: HTMLElement, b: Block) {
    const body = el.querySelector<HTMLElement>(":scope > .tg-body");
    if (!body) return;
    const id = b.id;
    const inner = createBlockEditor(body, b.body, {
      label: `${plainText(b.html) || "Collapsible section"} contents`,
      scrollArea: options.scrollArea ?? null,
      ...(options.images ? { images: options.images } : {}),
      ...(options.remoteImages ? { remoteImages: options.remoteImages } : {}),
      ...(options.inDialog === true ? { inDialog: true } : {}),
      onChange: (md) => {
        // Undo swaps in copies of the blocks, so find the current one.
        const current = byId(id);
        if (current) current.body = md;
        changed();
      },
    });
    nested.set(id, inner);
    // A toggle opened after an agent's edit landed highlights the edit inside it too.
    inner.mark(nestedMarks());
  }
  function unmountNested() {
    nested.forEach((inner, id) => {
      const b = byId(id);
      if (b) b.body = inner.markdown();
      inner.destroy();
    });
    nested.clear();
  }
  function syncAll() {
    blocks.forEach(syncOne);
  }
  /** The text block holding the caret (or the selection's start). */
  function curCe(): HTMLElement | null {
    const s = selection();
    if (!s?.rangeCount) return null;
    const ce = closestIn(s.getRangeAt(0).startContainer, ".ce");
    return ce && root.contains(ce) && !foreign(ce) ? ce : null;
  }
  /* In block mode the browser still needs a live selection inside the editor, or ⌘V / ⌘C never fire. */
  function holdRange() {
    const s = selection();
    if (!s) return;
    const r = document.createRange();
    r.selectNodeContents(root);
    s.removeAllRanges();
    s.addRange(r);
  }
  function focusRoot() {
    root.focus({ preventScroll: true });
    if (selected.size) holdRange();
    else selection()?.removeAllRanges();
  }
  function blockMode(ids: Iterable<string>) {
    selected = new Set(ids);
    selClasses();
    hideFmtForce();
    closePops();
    focusRoot();
  }
  function focusState(): Focus {
    if (document.activeElement !== root) return null;
    const ce = curCe();
    const b = ce && blockOf(ce);
    if (!ce || !b) return null;
    const c = caretInfo(ce);
    return { id: b.id, offset: c ? c.start : "end" };
  }
  function snapshot(): Snapshot {
    return { blocks: structuredClone(blocks), focus: focusState(), sel: [...selected] };
  }
  function pushHist() {
    hist.push(snapshot());
    if (hist.length > 300) hist.shift();
    fut = [];
  }
  function restore(s: Snapshot) {
    blocks = structuredClone(s.blocks);
    selected = new Set(s.sel);
    render(s.focus);
    if (!s.focus && selected.size) focusRoot();
    changed();
  }
  function endBurst() {
    if (burst !== null) window.clearTimeout(burst);
    burst = null;
  }
  function undo() {
    closePops();
    syncAll();
    const prev = hist.pop();
    if (!prev) return;
    fut.push(snapshot());
    restore(prev);
    endBurst();
  }
  function redo() {
    closePops();
    syncAll();
    const next = fut.pop();
    if (!next) return;
    hist.push(snapshot());
    restore(next);
    endBurst();
  }
  /** Wrap a structural edit: sync, snapshot, mutate, render. */
  function edit(fn: () => Focus | undefined, focus?: Focus, keepHidden = true) {
    syncAll();
    pushHist();
    endBurst();
    const previous = focusState();
    const before = commentsBefore();
    let f = fn();
    if (keepHidden) rehome(before);
    if (f === undefined) f = focus ?? null;
    if (
      (f === "none" || f === null) &&
      !selected.size &&
      previous &&
      previous !== "none" &&
      byId(previous.id)
    )
      f = previous;
    render(f);
    changed();
  }
  // Edits change blocks in place, so the comments inside them are read first.
  function commentsBefore(): BeforeEdit {
    return blocks.map((block) => ({ block, inner: innerComments(block) }));
  }
  /**
   * Hidden comments of blocks an edit removed move to the next block that's
   * left, or to an empty paragraph at the end, so deleting or merging text
   * doesn't drop a bot's markers. Comments inside text the edit deleted, or
   * turned into code, go before their block, or with its hidden ones if it's
   * gone; comments moved to another block, as when two merge, stay there.
   */
  function rehome(before: BeforeEdit) {
    const left = new Set(blocks.map((b) => b.id));
    // How many of each inner comment the edit lost.
    const lost = new Map<string, number>();
    for (const { inner } of before) for (const c of inner) lost.set(c, (lost.get(c) ?? 0) + 1);
    for (const c of blocks.flatMap(innerComments)) lost.set(c, (lost.get(c) ?? 0) - 1);
    const take = (inner: readonly string[]) =>
      inner.filter((c) => {
        const n = lost.get(c) ?? 0;
        if (n <= 0) return false;
        lost.set(c, n - 1);
        return true;
      });
    let carried = "";
    for (const { block: b, inner } of before) {
      if (!left.has(b.id)) {
        if (b.hidden !== "") carried = joinHidden(carried, ownLine(b.hidden));
        carried = joinHidden(carried, asHidden(take(inner)));
        continue;
      }
      const kept = byId(b.id);
      if (kept) kept.hidden = joinHidden(joinHidden(carried, kept.hidden), asHidden(take(inner)));
      carried = "";
    }
    if (carried !== "") blocks.push(makeBlock("p", "", { hidden: carried }));
  }
  function changed() {
    window.clearTimeout(changeTimer);
    changeTimer = window.setTimeout(flushChanges, 250);
  }
  function flushChanges() {
    nested.forEach((inner) => {
      inner.flush();
    });
    if (changeTimer === undefined) return;
    window.clearTimeout(changeTimer);
    changeTimer = undefined;
    options.onChange(currentMarkdown());
  }
  function currentMarkdown() {
    syncAll();
    return toMarkdown(blocks);
  }

  /* ---------- caret helpers ---------- */
  function caretInfo(ce: HTMLElement): CaretInfo | null {
    const s = selection();
    if (!s?.rangeCount) return null;
    const r = s.getRangeAt(0);
    if (!ce.contains(r.startContainer)) return null;
    const pre = document.createRange();
    pre.selectNodeContents(ce);
    pre.setEnd(r.startContainer, r.startOffset);
    const start = pre.toString().length;
    return {
      start,
      end: start + r.toString().length,
      collapsed: r.collapsed,
      len: ce.textContent.length,
    };
  }
  function setCaret(ce: HTMLElement | null, off: number | "end") {
    if (!ce) return;
    if (document.activeElement !== root) root.focus({ preventScroll: true });
    const s = selection();
    if (!s) return;
    const r = document.createRange();
    if (off === "end") {
      r.selectNodeContents(ce);
      r.collapse(false);
    } else {
      const w = document.createTreeWalker(ce, NodeFilter.SHOW_TEXT);
      let rem = off;
      let ok = false;
      for (let n = w.nextNode(); n; n = w.nextNode()) {
        const length = n.textContent?.length ?? 0;
        if (rem <= length) {
          r.setStart(n, rem);
          ok = true;
          break;
        }
        rem -= length;
      }
      if (!ok) {
        r.selectNodeContents(ce);
        r.collapse(off === 0);
      } else r.collapse(true);
    }
    s.removeAllRanges();
    s.addRange(r);
    ce.closest(".blk")?.scrollIntoView({ block: "nearest" });
  }
  function placeFocus(f: Focus) {
    if (f === null || f === "none") return;
    const b = byId(f.id);
    if (!b) return;
    if (!TEXT_TYPES.has(b.type)) {
      blockMode([b.id]);
      return;
    }
    setCaret(ceOf(f.id), f.offset);
  }
  function rangeIn(el: Node, a: number, z: number): Range {
    const r = document.createRange();
    const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    let pos = 0;
    let started = false;
    r.selectNodeContents(el);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      const length = n.textContent?.length ?? 0;
      if (!started && a <= pos + length) {
        r.setStart(n, a - pos);
        started = true;
      }
      if (started && z <= pos + length) {
        r.setEnd(n, z - pos);
        break;
      }
      pos += length;
    }
    if (!started) r.collapse(false);
    return r;
  }
  function selectRangeOffsets(ce: HTMLElement, a: number, z: number) {
    const s = selection();
    if (!s) return;
    s.removeAllRanges();
    s.addRange(rangeIn(ce, a, z));
  }
  function sliceHtml(b: Block, a: number, z: number): string {
    const d = document.createElement("div");
    d.innerHTML = b.html;
    const len = d.textContent.length;
    const end = Math.min(z, len);
    if (a >= end) return "";
    if (a <= 0 && end >= len) return b.html;
    const t = document.createElement("div");
    t.appendChild(rangeIn(d, a, end).cloneContents());
    return t.innerHTML;
  }

  /**
   * Cut a stretch of a block's text, in the model and on screen, without the
   * browser's editing commands (WebKit can skip those mid-event).
   */
  function cutText(b: Block, ce: HTMLElement, a: number, z: number) {
    syncOne(b);
    b.html = clean(sliceHtml(b, 0, a) + sliceHtml(b, z, Infinity));
    ce.innerHTML = b.html;
  }

  /* ---------- selections that span blocks ---------- */
  function pointInfo(node: Node, off: number, isEnd: boolean): { i: number; o: number } | null {
    if (node === root) {
      const kids = [...root.querySelectorAll<HTMLElement>(":scope > .blk")];
      const el = kids[Math.max(0, Math.min(kids.length - 1, isEnd ? off - 1 : off))];
      const b = el && byId(el.dataset["id"] ?? "");
      if (!b) return null;
      const ce = ceOf(b.id);
      return { i: idx(b.id), o: isEnd ? (ce?.textContent.length ?? 0) : 0 };
    }
    const b = blockOf(node);
    if (!b) return null;
    const ce = ceOf(b.id);
    if (!ce) return { i: idx(b.id), o: 0 };
    if (ce.contains(node)) {
      const r = document.createRange();
      r.selectNodeContents(ce);
      r.setEnd(node, off);
      return { i: idx(b.id), o: r.toString().length };
    }
    const after = ce.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING;
    return { i: idx(b.id), o: after ? ce.textContent.length : 0 };
  }
  /** The selection as block indexes + text offsets, or null when it isn't in the doc. */
  function rangeInfo(): RangeInfo | null {
    const s = selection();
    if (!s?.rangeCount) return null;
    const r = s.getRangeAt(0);
    const inside = (n: Node) => root.contains(n) || n === root;
    if (!inside(r.startContainer) || !inside(r.endContainer)) return null;
    if (closestIn(r.startContainer, ".cap, .cell") || foreign(r.startContainer)) return null;
    const a = pointInfo(r.startContainer, r.startOffset, false);
    const z = pointInfo(r.endContainer, r.endOffset, true);
    if (!a || !z) return null;
    // a triple-click ends at the start of the next block: pull it back
    while (z.i > a.i && z.o === 0 && TEXT_TYPES.has(at(z.i)?.type ?? "divider")) {
      z.i -= 1;
      const prev = at(z.i);
      z.o = prev ? (ceOf(prev.id)?.textContent.length ?? 0) : 0;
    }
    return {
      si: a.i,
      so: a.o,
      ei: z.i,
      eo: z.o,
      collapsed: r.collapsed && a.i === z.i && a.o === z.o,
    };
  }
  const isCross = (info: RangeInfo | null): info is RangeInfo =>
    !!info &&
    !info.collapsed &&
    (info.si !== info.ei || !TEXT_TYPES.has(at(info.si)?.type ?? "divider"));
  function selectInfo(info: RangeInfo) {
    const fb = at(info.si);
    const lb = at(info.ei);
    if (!fb || !lb) return;
    const fc = ceOf(fb.id);
    const lc = ceOf(lb.id);
    const r = document.createRange();
    const fe = blkEl(fb.id);
    const le = blkEl(lb.id);
    if (fc) {
      const x = rangeIn(fc, info.so, info.so);
      r.setStart(x.startContainer, x.startOffset);
    } else if (fe) r.setStartBefore(fe);
    if (lc) {
      const x = rangeIn(lc, info.eo, info.eo);
      r.setEnd(x.startContainer, x.startOffset);
    } else if (le) r.setEndAfter(le);
    const s = selection();
    s?.removeAllRanges();
    s?.addRange(r);
  }
  /** Delete a (possibly multi-block) selection; returns where the caret lands. */
  function deleteRange(info: RangeInfo): { id: string; offset: number } {
    syncAll();
    pushHist();
    endBurst();
    const { si, so, ei, eo } = info;
    const before = commentsBefore();
    const first = at(si);
    const last = at(ei);
    let focus: { id: string; offset: number };
    if (!first || !last) {
      const n = makeBlock("p");
      blocks = [n];
      focus = { id: n.id, offset: 0 };
    } else if (si === ei) {
      if (TEXT_TYPES.has(first.type)) {
        first.html = clean(sliceHtml(first, 0, so) + sliceHtml(first, eo, Infinity));
        focus = { id: first.id, offset: so };
      } else {
        const n = makeBlock("p", "", { hidden: ownLine(first.hidden) });
        first.hidden = "";
        blocks.splice(si, 1, n);
        focus = { id: n.id, offset: 0 };
      }
    } else {
      const firstText = TEXT_TYPES.has(first.type);
      const lastText = TEXT_TYPES.has(last.type);
      const tail = lastText ? sliceHtml(last, eo, Infinity) : "";
      if (firstText) {
        first.html = clean(
          sliceHtml(first, 0, so) +
            (isLiteral(first) && !isLiteral(last) ? escapeHtml(plainText(tail)) : tail),
        );
        blocks.splice(si + 1, ei - si);
        focus = { id: first.id, offset: so };
      } else if (lastText) {
        last.html = tail;
        blocks.splice(si, ei - si);
        focus = { id: last.id, offset: 0 };
      } else {
        const n = makeBlock("p", "", { hidden: ownLine(first.hidden) });
        first.hidden = "";
        blocks.splice(si, ei - si + 1, n);
        focus = { id: n.id, offset: 0 };
      }
    }
    if (!blocks.length) {
      const n = makeBlock("p");
      blocks.push(n);
      focus = { id: n.id, offset: 0 };
    }
    rehome(before);
    selected.clear();
    render(focus);
    changed();
    return focus;
  }
  function selectAllBlocks() {
    blockMode(blocks.map((b) => b.id));
  }

  /* ---------- copy as markdown + html ---------- */
  function toHtml(list: Block[]): string {
    let h = "";
    let open: string | null = null;
    const close = () => {
      if (open) {
        h += `</${open}>`;
        open = null;
      }
    };
    list.forEach((b) => {
      const listTag =
        b.type === "bullet" || b.type === "todo" ? "ul" : b.type === "numbered" ? "ol" : null;
      if (listTag !== open) {
        close();
        if (listTag) {
          h += `<${listTag}>`;
          open = listTag;
        }
      }
      if (listTag) {
        h += `<li data-lvl="${b.lvl}">${b.type === "todo" ? `<input type="checkbox"${b.checked ? " checked" : ""}>` : ""}${b.html}</li>`;
        return;
      }
      if (isHeading(b)) h += `<${b.type}>${b.html}</${b.type}>`;
      else if (b.type === "quote" || b.type === "callout")
        h += `<blockquote>${b.type === "callout" ? `${b.emoji || "💡"} ` : ""}${b.html}</blockquote>`;
      else if (isLiteral(b)) h += `<pre><code>${b.html}</code></pre>`;
      else if (b.type === "table")
        h += `<table>${b.rows.map((row, r) => `<tr>${row.map((cell) => (r === 0 ? `<th>${cell}</th>` : `<td>${cell}</td>`)).join("")}</tr>`).join("")}</table>`;
      else if (b.type === "toggle") h += `<details><summary>${b.html}</summary></details>`;
      else if (b.type === "footnote") h += `<p>[^${escapeHtml(b.fn)}]: ${b.html}</p>`;
      else if (b.type === "divider") h += "<hr>";
      else if (b.type === "html") h += htmlBlockPreview(b.body, currentColorScheme(), false);
      else if (b.type === "image") {
        const caption = escapeHtml(plainText(b.cap));
        if (isLinkedImage(b.src))
          h += `<a href="${escapeHtml(b.src)}">${caption || "Open image"}</a>`;
        else if (b.src.startsWith("data:image/"))
          h += `<img src="${escapeHtml(b.src)}" alt="${caption}">`;
        else h += caption;
      } else h += `<p>${b.html}</p>`;
    });
    close();
    return h;
  }
  function onCopy(e: ClipboardEvent, cut: boolean) {
    const active = document.activeElement;
    if (!(active === root || (active && root.contains(active)))) return;
    if (closestIn(active, ".cap, .cell") || foreign(active)) return;
    let list: Block[];
    let info: RangeInfo | null = null;
    // Hidden comments stay where they are rather than travel with copies.
    if (selected.size) list = blocks.filter((b) => selected.has(b.id)).map(withoutComments);
    else {
      info = rangeInfo();
      if (!isCross(info)) return;
      const span = info;
      syncAll();
      list = blocks.slice(span.si, span.ei + 1).map((b, k) => {
        const c = { ...b };
        if (TEXT_TYPES.has(b.type))
          c.html = sliceHtml(
            b,
            k === 0 ? span.so : 0,
            span.si + k === span.ei ? span.eo : Infinity,
          );
        return withoutComments(c);
      });
    }
    e.preventDefault();
    e.clipboardData?.setData("text/plain", toMarkdown(list));
    e.clipboardData?.setData("text/html", toHtml(list));
    if (cut) {
      if (selected.size) removeBlocks(new Set(selected));
      else if (info) deleteRange(info);
    }
  }
  /** Insert sanitized inline HTML at the selection; caret lands after it. */
  function insertHtmlAtCaret(html: string, trailingZw = false) {
    const s = selection();
    if (!s?.rangeCount) return;
    const r = s.getRangeAt(0);
    r.deleteContents();
    const frag = r.createContextualFragment(html);
    const last = trailingZw ? document.createTextNode("\u200b") : frag.lastChild;
    if (trailingZw && last) frag.appendChild(last);
    r.insertNode(frag);
    if (!last) return;
    const after = document.createRange();
    if (last.nodeType === Node.TEXT_NODE) after.setStart(last, last.textContent?.length ?? 0);
    else after.setStartAfter(last);
    after.collapse(true);
    s.removeAllRanges();
    s.addRange(after);
  }
  function insertNewlineInCode(ce: HTMLElement) {
    const s = selection();
    if (!s?.rangeCount) return;
    const r = s.getRangeAt(0);
    r.deleteContents();
    const nl = document.createTextNode("\n");
    r.insertNode(nl);
    const tailRange = document.createRange();
    tailRange.setStartAfter(nl);
    tailRange.setEnd(ce, ce.childNodes.length);
    const atEnd = !tailRange.toString().replace(/\u200b/g, "").length;
    let tail: Node = nl;
    if (atEnd) {
      tail = document.createTextNode("\u200b");
      nl.after(tail);
    }
    const c = document.createRange();
    if (atEnd) c.setStart(tail, 0);
    else c.setStartAfter(nl);
    c.collapse(true);
    s.removeAllRanges();
    s.addRange(c);
    const b = blockOf(ce);
    if (b) {
      syncOne(b);
      paintCode(b);
      if (b.type === "math") repaintSoon(b);
    }
    changed();
  }
  function splitAtCaret(ce: HTMLElement): { before: string; after: string } {
    const s = selection();
    if (!s?.rangeCount) return { before: clean(ce.innerHTML), after: "" };
    const r = s.getRangeAt(0);
    if (!r.collapsed) r.deleteContents();
    const after = document.createRange();
    after.setStart(r.startContainer, r.startOffset);
    after.setEnd(ce, ce.childNodes.length);
    const d = document.createElement("div");
    d.appendChild(after.extractContents());
    return { before: clean(ce.innerHTML), after: clean(d.innerHTML) };
  }
  function caretRect(ce: HTMLElement): Anchor {
    const s = selection();
    if (!s?.rangeCount) return ce.getBoundingClientRect();
    const r = s.getRangeAt(0).cloneRange();
    r.collapse(true);
    const first = r.getClientRects()[0];
    if (first) return first;
    const c = caretInfo(ce);
    const cr = ce.getBoundingClientRect();
    const lh = lineHeightOf(ce);
    return !c || c.start === 0
      ? { top: cr.top, bottom: cr.top + lh, left: cr.left }
      : { top: cr.bottom - lh, bottom: cr.bottom, left: cr.left };
  }
  function lineEdge(ce: HTMLElement, dir: number): boolean {
    const cr = ce.getBoundingClientRect();
    const rr = caretRect(ce);
    const lh = lineHeightOf(ce);
    const style = getComputedStyle(ce);
    const pt = Number.parseFloat(style.paddingTop) || 0;
    const pb = Number.parseFloat(style.paddingBottom) || 0;
    return dir < 0 ? rr.top - (cr.top + pt) < lh * 0.6 : cr.bottom - pb - rr.bottom < lh * 0.6;
  }
  function moveToBlock(fromId: string, dir: number, x: number): boolean {
    let i = idx(fromId) + dir;
    while (i >= 0 && i < blocks.length && !TEXT_TYPES.has(at(i)?.type ?? "divider")) i += dir;
    const target = at(i);
    if (!target) return false;
    const ce = ceOf(target.id);
    if (!ce) return false;
    const r = ce.getBoundingClientRect();
    const lh = lineHeightOf(ce);
    if (document.activeElement !== root) root.focus({ preventScroll: true });
    const y = dir < 0 ? r.bottom - lh / 2 - 2 : r.top + lh / 2 + 4;
    const pos = caretRangeAt(Math.min(Math.max(x, r.left + 1), r.right - 1), y);
    if (pos && ce.contains(pos.startContainer)) {
      const s = selection();
      s?.removeAllRanges();
      s?.addRange(pos);
      ce.closest(".blk")?.scrollIntoView({ block: "nearest" });
    } else setCaret(ce, dir < 0 ? "end" : 0);
    return true;
  }

  /* ---------- structural ops ---------- */
  function convert(b: Block, type: BlockType, keepFocus = true) {
    const ce = ceOf(b.id);
    const c = ce && caretInfo(ce);
    edit(() => {
      if (type === "divider") {
        b.type = "divider";
        b.html = "";
        const n = makeBlock("p");
        blocks.splice(idx(b.id) + 1, 0, n);
        return { id: n.id, offset: 0 };
      }
      if (type === "image") {
        b.type = "image";
        b.src = "";
        b.html = "";
        window.setTimeout(() => {
          openImgPicker(b.id);
        }, 0);
        return "none";
      }
      if (type === "table") {
        const t = makeBlock("table");
        blocks.splice(idx(b.id), 1, t);
        return "none";
      }
      turnInto(b, type);
      if (type !== "todo") b.checked = false;
      return keepFocus ? { id: b.id, offset: c ? c.start : "end" } : "none";
    });
  }
  function insertAfter(id: string, nb: Block, focus = true): Block {
    edit(() => {
      blocks.splice(idx(id) + 1, 0, nb);
      return focus ? { id: nb.id, offset: 0 } : "none";
    });
    return nb;
  }
  function removeBlocks(ids: Set<string>) {
    edit(() => {
      const first = Math.min(...[...ids].map(idx));
      blocks = blocks.filter((b) => !ids.has(b.id));
      selected.clear();
      if (!blocks.length) blocks.push(makeBlock("p"));
      const t = at(Math.max(0, first - 1));
      return t && TEXT_TYPES.has(t.type) ? { id: t.id, offset: "end" } : "none";
    });
  }
  function duplicate(ids: Set<string>) {
    edit(() => {
      const list = blocks.filter((b) => ids.has(b.id));
      const lastBlock = list[list.length - 1];
      if (!lastBlock) return "none";
      const copies = list.map((b) => ({ ...withoutComments(structuredClone(b)), id: newId() }));
      blocks.splice(idx(lastBlock.id) + 1, 0, ...copies);
      selected = new Set(copies.map((c) => c.id));
      return "none";
    });
    focusRoot();
  }
  function moveBlocks(ids: Set<string>, dir: number) {
    const list = blocks.filter((b) => ids.has(b.id));
    const firstBlock = list[0];
    const lastBlock = list[list.length - 1];
    if (!firstBlock || !lastBlock) return;
    const first = idx(firstBlock.id);
    const last = idx(lastBlock.id);
    if ((dir < 0 && first === 0) || (dir > 0 && last === blocks.length - 1)) return;
    const f = focusState();
    edit(() => {
      const rest = blocks.filter((b) => !ids.has(b.id));
      const anchor = dir < 0 ? at(first - 1) : at(last + 1);
      const target = (anchor ? rest.indexOf(anchor) : 0) + (dir < 0 ? 0 : 1);
      rest.splice(target, 0, ...list);
      blocks = rest;
      return f ?? "none";
    });
    if (!f) focusRoot();
  }
  function moveTo(ids: Set<string>, targetIndex: number) {
    edit(() => {
      const list = blocks.filter((b) => ids.has(b.id));
      const before = blocks.slice(0, targetIndex).filter((b) => !ids.has(b.id)).length;
      const rest = blocks.filter((b) => !ids.has(b.id));
      rest.splice(before, 0, ...list);
      blocks = rest;
      // a section heading never ends up with nothing under it to type into
      for (let k = blocks.length - 1; k >= 0; k -= 1) {
        const b = at(k);
        const next = at(k + 1);
        if (
          b &&
          (b.type === "h1" || b.type === "h2") &&
          (!next || next.type === "h1" || next.type === "h2")
        )
          blocks.splice(k + 1, 0, makeBlock("p"));
      }
      selected = new Set(list.map((b) => b.id));
      return "none";
    });
  }
  function setLvl(b: Block, d: number) {
    const prev = at(idx(b.id) - 1);
    const max = prev && INDENTABLE_TYPES.has(prev.type) ? Math.min(5, prev.lvl + 1) : 0;
    const lvl = Math.max(0, Math.min(max, b.lvl + d));
    if (lvl === b.lvl) return;
    const ce = ceOf(b.id);
    const c = ce && caretInfo(ce);
    edit(() => {
      b.lvl = lvl;
      return { id: b.id, offset: c ? c.start : "end" };
    });
  }
  function turnInto(b: Block, type: BlockType) {
    if (LITERAL_TYPES.has(type) && !isLiteral(b)) b.html = escapeHtml(plainText(b.html));
    else if (!LITERAL_TYPES.has(type) && isLiteral(b)) b.html = escapeHtml(plainText(b.html));
    b.type = type;
    if (!INDENTABLE_TYPES.has(type) && type !== "quote") b.lvl = 0;
    if (type === "callout" && !b.emoji) b.emoji = "💡";
    if (type === "code" && !b.lang) b.lang = "Auto";
    if (type === "footnote" && !b.fn) b.fn = nextFootnote();
  }
  /** The next unused numeric footnote label. */
  function nextFootnote(): string {
    const used = blocks
      .filter((x) => x.type === "footnote")
      .map((x) => Number(x.fn))
      .filter(Number.isFinite);
    return String(Math.max(0, ...used) + 1);
  }

  /* ---------- images (uploaded, or embedded by link) ---------- */
  function openImgPicker(id: string) {
    closePops();
    const el = blkEl(id);
    if (!el) return;
    const anchor = el.getBoundingClientRect();
    const store = options.images;
    const link = `<div class="imgpick-pane" data-pane="link"${store ? " hidden" : ""}><input type="url" placeholder="Paste an image link…" aria-label="Image link"><button type="button" class="imgpick-go" data-pk="embed">Add image link</button></div>`;
    const p = pop(
      "imgpick",
      store
        ? `<div class="tabsm" role="tablist"><button type="button" role="tab" class="on" aria-selected="true" data-tab="upload">Upload</button><button type="button" role="tab" aria-selected="false" data-tab="link">Embed link</button></div><div class="imgpick-pane" data-pane="upload"><button type="button" class="imgpick-go" data-pk="upload">Choose images</button><span class="imgpick-hint">PNG, JPEG, GIF, or WebP, up to 20 MB</span></div>${link}`
        : `<div class="tabsm"><button type="button" class="on">Embed link</button></div>${link}`,
    );
    const width = Math.min(420, anchor.width);
    p.style.width = `${String(width)}px`;
    place(p, {
      left: anchor.left + anchor.width / 2 - width / 2,
      top: anchor.bottom + 4,
      bottom: anchor.bottom,
    });
    const input = p.querySelector("input");
    const setImage = (src: string) => {
      closePops();
      edit(() => {
        const b = byId(id);
        if (b) {
          b.src = src;
          b.width = 100;
        }
        selected = new Set([id]);
        return "none";
      });
      focusRoot();
    };
    // The first image fills this block; the rest follow it as their own image blocks.
    const setImages = (first: string, rest: string[]) => {
      closePops();
      edit(() => {
        const b = byId(id);
        if (!b) return "none";
        b.src = first;
        b.width = 100;
        const added = rest.map((src) => makeBlock("image", "", { src }));
        blocks.splice(idx(id) + 1, 0, ...added);
        selected = new Set([id, ...added.map((nb) => nb.id)]);
        return "none";
      });
      focusRoot();
    };
    const embed = () => {
      const v = input?.value.trim() ?? "";
      if (!isLinkedImage(v)) {
        input?.focus();
        return;
      }
      setImage(v);
    };
    const upload = (button: HTMLElement) => {
      if (!store || button.hasAttribute("disabled")) return;
      button.setAttribute("disabled", "");
      button.textContent = "Uploading…";
      void store.upload().then((paths) => {
        const [first, ...rest] = paths;
        if (first !== undefined && byId(id)) setImages(first, rest);
        else if (button.isConnected) {
          button.removeAttribute("disabled");
          button.textContent = "Choose images";
        }
      });
    };
    const tab = (name: string) => {
      p.querySelectorAll<HTMLElement>("[data-tab]").forEach((t) => {
        const on = t.dataset["tab"] === name;
        t.classList.toggle("on", on);
        t.setAttribute("aria-selected", String(on));
      });
      p.querySelectorAll<HTMLElement>("[data-pane]").forEach((pane) => {
        pane.hidden = pane.dataset["pane"] !== name;
      });
      if (name === "link") input?.focus();
    };
    p.addEventListener("click", (e) => {
      const tabButton = closestIn(e.target, "[data-tab]");
      if (tabButton) tab(tabButton.dataset["tab"] ?? "upload");
      if (closestIn(e.target, "[data-pk=embed]")) embed();
      const uploadButton = closestIn(e.target, "[data-pk=upload]");
      if (uploadButton) upload(uploadButton);
    });
    input?.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        embed();
      }
      if (e.key === "Escape") closePops();
    });
    if (store) p.querySelector<HTMLElement>("[data-pk=upload]")?.focus();
    else input?.focus();
  }

  /* ---------- popovers ---------- */
  function pop(cls: string, html: string): HTMLElement {
    const p = document.createElement("div");
    p.className = `pop ${cls}`;
    p.innerHTML = html;
    document.body.appendChild(p);
    p.addEventListener("mousedown", (e) => {
      if (!closestIn(e.target, "input")) e.preventDefault();
    });
    if (menu && menu !== p) menu.remove();
    menu = p;
    return p;
  }
  function place(p: HTMLElement, r: Anchor) {
    const pw = p.offsetWidth;
    const ph = p.offsetHeight;
    const left = Math.max(8, Math.min(r.left, innerWidth - pw - 8));
    let top = r.bottom + 6;
    if (top + ph > innerHeight - 8 && r.top - ph - 6 > 8) top = r.top - ph - 6;
    p.style.left = `${String(left)}px`;
    p.style.top = `${String(Math.max(8, top))}px`;
  }
  function closePops() {
    if (menu) {
      menu.remove();
      menu = null;
    }
    slash = null;
  }
  function itemsHtml(list: readonly TypeInfo[], on: number): string {
    let group: string | null = null;
    let h = "";
    list.forEach((t, k) => {
      if (t.grp !== group) {
        group = t.grp;
        h += `<div class="grp">${group}</div>`;
      }
      const key = t.sc
        ? `<kbd>${MOD_LABEL}⌥${t.sc}</kbd>`
        : t.md
          ? `<kbd>${escapeHtml(t.md)}</kbd>`
          : "";
      h += `<button type="button" class="it${k === on ? " on" : ""}" data-k="${k}" role="option" aria-selected="${String(k === on)}"><span class="ic">${t.ic}</span><span class="tx"><span>${t.label}</span><small>${t.desc}</small></span>${key}</button>`;
    });
    return h || `<div class="none">No results</div>`;
  }
  function openSlash(b: Block, start: number) {
    const ce = ceOf(b.id);
    if (!ce) return;
    const r = caretRect(ce);
    const p = pop("slash", "");
    p.setAttribute("role", "listbox");
    slash = { id: b.id, start, q: "", on: 0, list: TYPES, misses: 0, el: p };
    drawSlash();
    place(p, r);
    p.addEventListener("click", (e) => {
      const k = closestIn(e.target, "[data-k]");
      if (k && slash) chooseSlash(slash.list[Number(k.dataset["k"])]);
    });
  }
  function drawSlash() {
    if (!slash) return;
    slash.el.innerHTML = itemsHtml(slash.list, slash.on);
    slash.el.querySelector(".it.on")?.scrollIntoView({ block: "nearest" });
  }
  function updateSlash() {
    if (!slash) return;
    const ce = ceOf(slash.id);
    const c = ce && caretInfo(ce);
    const text = ce?.textContent ?? "";
    if (!c || c.start <= slash.start || text[slash.start] !== "/") {
      closePops();
      return;
    }
    const q = text.slice(slash.start + 1, c.start).toLowerCase();
    if (/\s\s/.test(q) || q.length > 24) {
      closePops();
      return;
    }
    const list = TYPES.filter((t) => !q || t.label.toLowerCase().includes(q) || t.keys.includes(q));
    slash.misses = list.length ? 0 : slash.misses + 1;
    if (slash.misses > 2) {
      closePops();
      return;
    }
    slash.q = q;
    slash.list = list;
    slash.on = 0;
    drawSlash();
  }
  function chooseSlash(t: TypeInfo | undefined) {
    if (!slash || !t) return;
    const b = byId(slash.id);
    const ce = b && ceOf(b.id);
    if (!b || !ce) return;
    const c = caretInfo(ce) ?? { start: slash.start + 1 + slash.q.length };
    const start = slash.start;
    closePops();
    cutText(b, ce, start, Math.max(start + 1, c.start));
    if (isEmpty(b) && !isLiteral(b)) {
      convert(b, t.type);
      return;
    }
    const nb = makeBlock(t.type, "", t.type === "footnote" ? { fn: nextFootnote() } : {});
    insertAfter(b.id, nb, TEXT_TYPES.has(t.type));
    if (t.type === "image") openImgPicker(nb.id);
    if (t.type === "divider") insertAfter(nb.id, makeBlock("p"));
  }
  /** Tab and Enter move between a table's cells; Escape selects the table. */
  function onCellKey(e: KeyboardEvent, cell: HTMLElement) {
    const b = blockOf(cell);
    if (!b) return;
    const r = Number(cell.dataset["r"]);
    const c = Number(cell.dataset["c"]);
    const width = Math.max(1, ...b.rows.map((row) => row.length));
    if (isMod(e) && e.key.toLowerCase() === "z") {
      e.preventDefault();
      if (e.shiftKey) redo();
      else undo();
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      cell.blur();
      blockMode([b.id]);
      return;
    }
    if (e.key === "Tab" || e.key === "Enter") {
      e.preventDefault();
      let nr = r;
      let nc = c;
      if (e.key === "Enter") nr = e.shiftKey ? r - 1 : r + 1;
      else if (e.shiftKey) {
        nc -= 1;
        if (nc < 0) {
          nc = width - 1;
          nr -= 1;
        }
      } else {
        nc += 1;
        if (nc >= width) {
          nc = 0;
          nr += 1;
        }
      }
      if (nr < 0) return;
      if (nr >= b.rows.length) {
        // Past the last row: Tab adds a row; Enter leaves the table.
        if (e.key === "Tab") {
          tableAction(b, "row+", { r: b.rows.length - 1, c: 0 });
          focusCell(b.id, nr, 0);
        } else insertAfter(b.id, makeBlock("p"));
        return;
      }
      focusCell(b.id, nr, nc);
    }
  }
  function focusCell(id: string, r: number, c: number) {
    const cell = blkEl(id)?.querySelector<HTMLElement>(
      `.cell[data-r="${String(r)}"][data-c="${String(c)}"]`,
    );
    if (!cell) return;
    cell.focus();
    const range = document.createRange();
    range.selectNodeContents(cell);
    range.collapse(false);
    const s = selection();
    s?.removeAllRanges();
    s?.addRange(range);
  }
  /** Add or remove the focused cell's row or column, or align its column. */
  function tableAction(b: Block, action: string, at?: { r: number; c: number }) {
    const pos = at ?? (cellFocus?.id === b.id ? cellFocus : { r: b.rows.length - 1, c: 0 });
    const width = Math.max(1, ...b.rows.map((row) => row.length));
    edit(() => {
      if (action === "row+")
        b.rows.splice(
          pos.r + 1,
          0,
          Array.from({ length: width }, () => ""),
        );
      if (action === "row-" && b.rows.length > 2 && pos.r > 0) b.rows.splice(pos.r, 1);
      if (action === "col+") {
        b.rows.forEach((row) => row.splice(pos.c + 1, 0, ""));
        b.align.splice(pos.c + 1, 0, null);
      }
      if (action === "col-" && width > 1) {
        b.rows.forEach((row) => row.splice(pos.c, 1));
        b.align.splice(pos.c, 1);
      }
      if (action.startsWith("al-")) {
        const a = action.slice(3);
        b.align[pos.c] = a === "left" ? "left" : a === "center" ? "center" : "right";
      }
      return "none";
    });
    if (action === "row+") focusCell(b.id, pos.r + 1, pos.c);
    else if (action === "col+") focusCell(b.id, pos.r, pos.c + 1);
    else
      focusCell(
        b.id,
        Math.min(pos.r, b.rows.length - 1),
        Math.min(pos.c, (b.rows[0]?.length ?? 1) - 1),
      );
  }
  function openLangMenu(b: Block, anchor: Anchor) {
    closePops();
    const p = pop(
      "bmenu langmenu",
      `<div class="grp">Language</div>${CODE_LANGUAGES.map(
        (lang) =>
          `<button type="button" class="it" data-lang="${escapeHtml(lang)}"><span>${escapeHtml(lang === "Auto" ? "Auto-detect" : lang)}</span>${lang === (b.lang || "Auto") ? "<kbd>✓</kbd>" : ""}</button>`,
      ).join("")}`,
    );
    p.style.width = "200px";
    place(p, anchor);
    p.addEventListener("click", (e) => {
      const lang = CODE_LANGUAGES.find(
        (x) => x === closestIn(e.target, "[data-lang]")?.dataset["lang"],
      );
      if (!lang) return;
      closePops();
      edit(() => {
        b.lang = lang;
        return "none";
      });
    });
  }
  function openBlockMenu(b: Block, anchor: Anchor, showTurn = false) {
    closePops();
    const acts = [
      { k: "turn", label: "Turn into", ic: "↻", sub: true, show: TEXT_TYPES.has(b.type) },
      { k: "dup", label: "Duplicate", ic: "⧉", kbd: `${MOD_LABEL}D` },
      { k: "up", label: "Move up", ic: "↑", kbd: `${MOD_LABEL}⇧↑` },
      { k: "down", label: "Move down", ic: "↓", kbd: `${MOD_LABEL}⇧↓` },
      { k: "img", label: "Replace image", ic: "🖼", show: b.type === "image" },
      { k: "del", label: "Delete", ic: "🗑", kbd: "Del" },
    ].filter((a) => a.show !== false);
    const ids = selected.has(b.id) && selected.size > 1 ? new Set(selected) : new Set([b.id]);
    const p = pop("bmenu", "");
    const draw = (turn: boolean) => {
      let h = acts
        .map(
          (a) =>
            `<button type="button" class="it" data-a="${a.k}"><span class="ic sm">${a.ic}</span><span>${a.label}</span>${a.kbd ? `<kbd>${a.kbd}</kbd>` : a.sub ? "<kbd>›</kbd>" : ""}</button>`,
        )
        .join("");
      if (turn)
        h += `<div class="sep"></div><div class="grp">Turn into</div>${TYPES.filter((t) =>
          TEXT_TYPES.has(t.type),
        )
          .map(
            (t) =>
              `<button type="button" class="it" data-turn="${t.type}"><span class="ic sm">${t.ic}</span><span>${t.label}</span>${t.type === b.type ? "<kbd>✓</kbd>" : ""}</button>`,
          )
          .join("")}`;
      p.innerHTML = h;
    };
    p.style.width = "240px";
    draw(showTurn);
    place(p, anchor);
    p.addEventListener("click", (e) => {
      const a = closestIn(e.target, "[data-a]")?.dataset["a"];
      const turn = TYPES.find(
        (t) => t.type === closestIn(e.target, "[data-turn]")?.dataset["turn"],
      );
      if (a === "turn") {
        draw(true);
        place(p, anchor);
        return;
      }
      closePops();
      if (turn) {
        selected.clear();
        convert(b, turn.type);
      }
      if (a === "dup") duplicate(ids);
      if (a === "up") {
        selected = ids;
        moveBlocks(ids, -1);
      }
      if (a === "down") {
        selected = ids;
        moveBlocks(ids, 1);
      }
      if (a === "del") removeBlocks(ids);
      if (a === "img") openImgPicker(b.id);
    });
  }

  /* ---------- selection toolbar ---------- */
  function fmtState(): Record<string, boolean> {
    const s = selection();
    const n = elementOf(s?.anchorNode ?? null);
    const inTag = (t: string) => {
      const found = n?.closest(t);
      return !!found && root.contains(found);
    };
    return {
      b: commandState("bold"),
      i: commandState("italic"),
      u: commandState("underline"),
      s: commandState("strikeThrough"),
      code: inTag("code"),
      mark: inTag("mark"),
      a: inTag("a"),
    };
  }
  function ensureFmt(): HTMLElement {
    if (fmt) return fmt;
    const bar = document.createElement("div");
    bar.className = "pop fmt";
    bar.setAttribute("role", "toolbar");
    bar.setAttribute("aria-label", "Format text");
    document.body.appendChild(bar);
    bar.addEventListener("mousedown", (e) => {
      if (!closestIn(e.target, "input")) e.preventDefault();
    });
    bar.addEventListener("click", (e) => {
      const c = closestIn(e.target, "[data-f]")?.dataset["f"];
      if (c) applyFmt(c);
    });
    fmt = bar;
    return bar;
  }
  function showFmt() {
    const s = selection();
    if (!s?.rangeCount || s.isCollapsed || dragging || selected.size) {
      hideFmt();
      return;
    }
    const info = rangeInfo();
    if (!info || info.collapsed) {
      hideFmt();
      return;
    }
    const span = blocks.slice(info.si, info.ei + 1);
    const b = at(info.si);
    if (!b || !span.some((x) => TEXT_TYPES.has(x.type) && !isLiteral(x))) {
      hideFmt();
      return;
    }
    const bar = ensureFmt();
    if (bar.dataset["mode"] === "link") return;
    const rect = s.getRangeAt(0).getBoundingClientRect();
    const st = fmtState();
    bar.dataset["id"] = b.id;
    const types = new Set(span.map((x) => x.type));
    const label =
      info.si !== info.ei
        ? types.size === 1
          ? (TYPE_BY[b.type]?.label ?? "Text")
          : `${String(span.length)} blocks`
        : (TYPE_BY[b.type]?.label ?? "Text");
    const buttons: [string, string, string, string][] = [
      ["b", "<b>B</b>", "Bold", `${MOD_LABEL}B`],
      ["i", "<i>i</i>", "Italic", `${MOD_LABEL}I`],
      ["u", "<u>U</u>", "Underline", `${MOD_LABEL}U`],
      ["s", "<s>S</s>", "Strikethrough", `${MOD_LABEL}⇧S`],
      ["code", '<span class="fmt-code">&lt;/&gt;</span>', "Inline code", `${MOD_LABEL}E`],
      ["mark", '<span class="fmt-mark">H</span>', "Highlight", `${MOD_LABEL}⇧H`],
      ["a", "Link", "Link", `${MOD_LABEL}K`],
    ];
    bar.innerHTML =
      `<button type="button" data-f="turn" title="Turn into">${label} ▾</button><span class="vs"></span>` +
      buttons
        .map(
          ([k, h, t, kb]) =>
            `<button type="button" data-f="${k}" class="${st[k] ? "on" : ""}" title="${t} (${kb})" aria-pressed="${String(!!st[k])}">${h}</button>`,
        )
        .join("") +
      (options.onComment
        ? '<span class="vs"></span><button type="button" data-f="comment" title="Comment on this text">Comment</button>'
        : "");
    bar.style.display = "flex";
    const w = bar.offsetWidth;
    bar.style.left = `${String(Math.max(8, Math.min(innerWidth - w - 8, rect.left + rect.width / 2 - w / 2)))}px`;
    bar.style.top = `${String(rect.top - bar.offsetHeight - 8 > 8 ? rect.top - bar.offsetHeight - 8 : rect.bottom + 8)}px`;
  }
  function hideFmt() {
    if (fmt && fmt.dataset["mode"] !== "link") fmt.style.display = "none";
  }
  function hideFmtForce() {
    if (fmt) {
      fmt.dataset["mode"] = "";
      fmt.style.display = "none";
    }
  }
  function toggleWrap(tag: string) {
    const s = selection();
    if (!s?.rangeCount) return;
    const r = s.getRangeAt(0);
    const anc = elementOf(r.commonAncestorContainer)?.closest(tag);
    if (anc && root.contains(anc)) {
      const parent = anc.parentNode;
      const first = anc.firstChild;
      const last = anc.lastChild;
      if (parent) while (anc.firstChild) parent.insertBefore(anc.firstChild, anc);
      anc.remove();
      if (first && last) {
        const rr = document.createRange();
        rr.setStartBefore(first);
        rr.setEndAfter(last);
        s.removeAllRanges();
        s.addRange(rr);
      }
      return;
    }
    const frag = r.extractContents();
    frag.querySelectorAll(tag).forEach((x) => {
      x.replaceWith(...x.childNodes);
    });
    const el = document.createElement(tag);
    el.appendChild(frag);
    r.insertNode(el);
    const rr = document.createRange();
    rr.selectNodeContents(el);
    s.removeAllRanges();
    s.addRange(rr);
  }
  /** Wrap or unwrap code or mark across every block in the selection. */
  function wrapAcross(tag: string) {
    const info = rangeInfo();
    if (!info) return;
    if (info.si === info.ei) {
      toggleWrap(tag);
      return;
    }
    for (let i = info.si; i <= info.ei; i += 1) {
      const b = at(i);
      const ce = b && ceOf(b.id);
      if (!b || !ce || !TEXT_TYPES.has(b.type) || isLiteral(b)) continue;
      const len = ce.textContent.length;
      const a = i === info.si ? info.so : 0;
      const z = i === info.ei ? info.eo : len;
      if (a >= z) continue;
      const s = selection();
      s?.removeAllRanges();
      s?.addRange(rangeIn(ce, a, z));
      toggleWrap(tag);
    }
    selectInfo(info);
  }
  const spanIds = () => {
    const info = rangeInfo();
    return info ? blocks.slice(info.si, info.ei + 1).map((b) => b.id) : [];
  };
  /** Hand the selected text, within its first block, to `onComment`. */
  function commentOnSelection() {
    const s = selection();
    const info = rangeInfo();
    const first = info && at(info.si);
    if (!s?.rangeCount || !info || !first) return;
    const range = s.getRangeAt(0).cloneRange();
    const ce = ceOf(first.id);
    if (info.ei !== info.si && ce) range.setEnd(ce, ce.childNodes.length);
    const quote = range.toString().trim();
    hideFmtForce();
    if (quote === "") return;
    const headings = blocks.flatMap((x, index) =>
      isHeading(x) ? [{ index, text: plainText(x.html).trim() }] : [],
    );
    options.onComment?.(quote, sectionAt(headings, info.si));
  }
  function applyFmt(c: string) {
    const b = byId(fmt?.dataset["id"] ?? "");
    if (c === "comment") {
      commentOnSelection();
      return;
    }
    if (c === "turn") {
      const r = fmt?.getBoundingClientRect();
      const ids = spanIds();
      hideFmtForce();
      if (!r) return;
      if (ids.length > 1) {
        openTurnMenu(ids, r);
        return;
      }
      if (b) openBlockMenu(b, r, true);
      return;
    }
    if (c === "a") {
      linkMode();
      return;
    }
    const ids = spanIds();
    syncAll();
    pushHist();
    endBurst();
    if (c === "b") exec("bold");
    if (c === "i") exec("italic");
    if (c === "u") exec("underline");
    if (c === "s") exec("strikeThrough");
    if (c === "code") wrapAcross("code");
    if (c === "mark") wrapAcross("mark");
    ids.forEach((i) => {
      const x = byId(i);
      if (x) syncOne(x);
    });
    changed();
    showFmt();
  }
  function applyFmtKey(k: string) {
    const ids = spanIds();
    syncAll();
    pushHist();
    endBurst();
    if (k === "s") exec("strikeThrough");
    else wrapAcross(k);
    ids.forEach((i) => {
      const x = byId(i);
      if (x) syncOne(x);
    });
    changed();
    showFmt();
  }
  function openTurnMenu(ids: string[], anchor: Anchor) {
    closePops();
    const p = pop(
      "bmenu",
      `<div class="grp">Turn ${String(ids.length)} blocks into</div>${TYPES.filter((t) =>
        TEXT_TYPES.has(t.type),
      )
        .map(
          (t) =>
            `<button type="button" class="it" data-turn="${t.type}"><span class="ic sm">${t.ic}</span><span>${t.label}</span></button>`,
        )
        .join("")}`,
    );
    p.style.width = "240px";
    place(p, anchor);
    p.addEventListener("click", (e) => {
      const turn = TYPES.find(
        (t) => t.type === closestIn(e.target, "[data-turn]")?.dataset["turn"],
      );
      if (!turn) return;
      closePops();
      edit(() => {
        ids.forEach((i) => {
          const b = byId(i);
          if (b && TEXT_TYPES.has(b.type)) turnInto(b, turn.type);
        });
        selected = new Set(ids);
        return "none";
      });
      focusRoot();
    });
  }
  function linkMode() {
    const s = selection();
    if (!s?.rangeCount || s.isCollapsed) return;
    const saved = s.getRangeAt(0).cloneRange();
    const existing = elementOf(saved.commonAncestorContainer)?.closest("a");
    showFmt();
    const bar = ensureFmt();
    bar.dataset["mode"] = "link";
    bar.innerHTML = `<input type="url" placeholder="Paste a link…" aria-label="Link URL" value="${existing ? escapeHtml(existing.getAttribute("href") ?? "") : ""}"><button type="button" data-l="ok">${existing ? "Update" : "Link"}</button>${existing ? '<button type="button" data-l="rm">Remove</button>' : ""}`;
    const input = bar.querySelector("input");
    input?.focus();
    input?.select();
    const done = (url: string | null) => {
      bar.dataset["mode"] = "";
      root.focus({ preventScroll: true });
      const sel = selection();
      sel?.removeAllRanges();
      sel?.addRange(saved);
      if (url !== null) {
        syncAll();
        pushHist();
        endBurst();
        if (!url) exec("unlink");
        else {
          exec("createLink", /^(https?:|mailto:)/.test(url) ? url : `https://${url}`);
          root.querySelectorAll<HTMLAnchorElement>(".ce a").forEach((x) => {
            x.target = "_blank";
            x.rel = "noopener";
          });
        }
        syncAll();
        changed();
      }
      showFmt();
    };
    input?.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        done(input.value.trim());
      }
      if (e.key === "Escape") {
        e.preventDefault();
        done(null);
      }
    });
    bar.querySelector("[data-l=ok]")?.addEventListener("click", () => {
      done(input?.value.trim() ?? "");
    });
    bar.querySelector("[data-l=rm]")?.addEventListener("click", () => {
      done("");
    });
  }

  /* ---------- events ---------- */
  function onBeforeInput(e: InputEvent) {
    if (foreign(e.target)) return;
    if (e.inputType === "historyUndo") {
      e.preventDefault();
      undo();
      return;
    }
    if (e.inputType === "historyRedo") {
      e.preventDefault();
      redo();
      return;
    }
    if (!closestIn(e.target, ".cap, .cell")) {
      if (selected.size) {
        e.preventDefault();
        return;
      }
      const info = rangeInfo();
      if (isCross(info)) {
        if (e.inputType.startsWith("format")) {
          if (burst === null) {
            syncAll();
            pushHist();
          }
          window.setTimeout(() => {
            syncAll();
            changed();
          });
          return;
        }
        e.preventDefault();
        if (/^insertFrom(Paste|Drop)/.test(e.inputType)) return;
        deleteRange(info);
        if (/^insert(Text|ReplacementText|CompositionText)$/.test(e.inputType)) {
          const t = e.data ?? e.dataTransfer?.getData("text/plain");
          if (t) exec("insertText", t);
        }
        return;
      }
      const ce = curCe();
      if (!ce) {
        e.preventDefault();
        normalizeCaret();
        if (e.inputType === "insertText" && e.data && curCe()) exec("insertText", e.data);
        return;
      }
      // word/line deletes that would run past a block's edge
      const b = blockOf(ce);
      const c = caretInfo(ce);
      if (b && c?.collapsed && /^delete.*Backward$/.test(e.inputType) && c.start === 0) {
        e.preventDefault();
        backspaceAtStart(b);
        return;
      }
      if (b && c?.collapsed && /^delete.*Forward$/.test(e.inputType) && c.start === c.len) {
        e.preventDefault();
        deleteAtEnd(b);
        return;
      }
    }
    if (burst === null) {
      syncAll();
      pushHist();
    } else window.clearTimeout(burst);
    burst = window.setTimeout(() => {
      burst = null;
    }, 900);
  }
  /** Keep a collapsed caret inside a block's text, never between blocks or on a marker. */
  function normalizeCaret() {
    if (selected.size || document.activeElement !== root) return;
    const s = selection();
    if (!s?.rangeCount || !s.isCollapsed) return;
    const n = s.anchorNode;
    if (!n || !(root.contains(n) || n === root)) return;
    if (closestIn(n, ".ce") || closestIn(n, ".cap, .cell") || foreign(n)) return;
    let blk = closestIn(n, ".blk");
    let atEnd = false;
    if (!blk || !root.contains(blk)) {
      const kids = [...root.querySelectorAll<HTMLElement>(":scope > .blk")];
      const k = n === root ? s.anchorOffset : 0;
      blk = kids[Math.min(kids.length - 1, k)] ?? null;
      atEnd = k >= kids.length;
    }
    const b = blk && byId(blk.dataset["id"] ?? "");
    if (!b) return;
    if (!TEXT_TYPES.has(b.type)) {
      let i = idx(b.id);
      while (i < blocks.length && !TEXT_TYPES.has(at(i)?.type ?? "divider")) i += 1;
      if (i >= blocks.length) {
        i = idx(b.id);
        while (i >= 0 && !TEXT_TYPES.has(at(i)?.type ?? "divider")) i -= 1;
      }
      const target = at(i);
      if (target) setCaret(ceOf(target.id), 0);
      return;
    }
    const ce = ceOf(b.id);
    if (!ce) return;
    const after = !atEnd && ce.compareDocumentPosition(n) & Node.DOCUMENT_POSITION_FOLLOWING;
    setCaret(ce, atEnd || after ? "end" : 0);
  }
  function markCur() {
    if (selected.size) {
      root.querySelectorAll(".blk.cur").forEach((x) => {
        x.classList.remove("cur");
      });
      return;
    }
    const ce = curCe();
    const cur = ce && document.activeElement === root ? ce.closest(".blk") : null;
    root.querySelectorAll(".blk.cur").forEach((x) => {
      if (x !== cur) x.classList.remove("cur");
    });
    cur?.classList.add("cur");
  }
  function backspaceAtStart(b: Block) {
    if (isLiteral(b) && !isEmpty(b)) return;
    if (b.type !== "p") {
      convert(b, "p");
      return;
    }
    if (b.lvl) {
      setLvl(b, -1);
      return;
    }
    const i = idx(b.id);
    const prev = at(i - 1);
    if (!prev) return;
    if (!TEXT_TYPES.has(prev.type)) {
      if (isEmpty(b)) {
        edit(() => {
          blocks.splice(i, 1);
          selected = new Set([prev.id]);
          return "none";
        });
        focusRoot();
      } else blockMode([prev.id]);
      return;
    }
    syncAll();
    const off = plainText(prev.html).length;
    edit(() => {
      prev.html = isLiteral(prev)
        ? prev.html + escapeHtml(plainText(b.html))
        : clean(prev.html + b.html);
      blocks.splice(i, 1);
      return { id: prev.id, offset: off };
    });
  }
  function deleteAtEnd(b: Block) {
    const i = idx(b.id);
    const next = at(i + 1);
    if (!next) return;
    if (!TEXT_TYPES.has(next.type)) {
      blockMode([next.id]);
      return;
    }
    syncAll();
    const off = plainText(b.html).length;
    edit(() => {
      b.html = clean(b.html + (isLiteral(b) ? escapeHtml(plainText(next.html)) : next.html));
      blocks.splice(i + 1, 1);
      return { id: b.id, offset: off };
    });
  }
  function onInput(e: Event) {
    if (foreign(e.target)) return;
    const inputType = e instanceof InputEvent ? e.inputType : "";
    const data = e instanceof InputEvent ? e.data : null;
    const cell = closestIn(e.target, ".cell");
    if (cell) {
      const b = blockOf(cell);
      if (b) {
        const inner = innerComments(b);
        syncOne(b);
        keepLostComments(b, inner);
      }
      changed();
      return;
    }
    const ce = closestIn(e.target, ".cap") ?? curCe();
    const b = ce && blockOf(ce);
    if (!ce || !b) return;
    const inner = innerComments(b);
    // An emptied block loses the browser's stray <br>s, but not the hidden comments it holds.
    if (!ce.textContent && !ce.querySelector("img")) {
      [...ce.childNodes].forEach((n) => {
        if (n.nodeType !== Node.COMMENT_NODE && !hasComment(n)) n.remove();
      });
    }
    if (ce.classList.contains("cap")) {
      const cap = clean(ce.innerHTML);
      if (cap !== b.cap) stale(b.id);
      b.cap = cap;
      keepLostComments(b, inner);
      changed();
      return;
    }
    syncOne(b);
    keepLostComments(b, inner);
    paintCode(b);
    if (b.type === "math") repaintSoon(b);
    const c = caretInfo(ce);
    // markdown shortcuts at the start of a text block
    if (inputType === "insertText" && c && !isLiteral(b)) {
      const text = ce.textContent;
      const before = text.slice(0, c.start).replace(/\u00a0/g, " ");
      if (data === " " && (b.type === "p" || LIST_TYPES.has(b.type) || b.type === "quote")) {
        const key = before.slice(0, -1);
        const target = MARKDOWN_SHORTCUTS[key];
        if (
          before.endsWith(" ") &&
          target &&
          (b.type === "p" ||
            (LIST_TYPES.has(b.type) && LIST_TYPES.has(target) && target !== b.type))
        ) {
          cutText(b, ce, 0, before.length);
          edit(() => {
            b.type = target;
            b.checked = key === "[x]";
            if (!INDENTABLE_TYPES.has(b.type)) b.lvl = 0;
            return { id: b.id, offset: 0 };
          });
          return;
        }
      }
      if (data === "-" && b.type === "p" && text === "---") {
        ce.textContent = "";
        syncOne(b);
        convert(b, "divider");
        return;
      }
      if (data === "`" && b.type === "p" && text === "```") {
        ce.textContent = "";
        syncOne(b);
        convert(b, "code");
        return;
      }
      if (data === "/" && !slash) {
        const prev = text[c.start - 2];
        if (c.start === 1 || /\s/.test(prev ?? " ")) openSlash(b, c.start - 1);
      } else if (slash) updateSlash();
      // inline markdown: `code`, **bold**, *italic*, ~~strike~~ when the closing mark is typed
      // :emoji: shortcodes become the emoji
      const shortcode = data === ":" ? /:([a-z0-9_+-]+):$/.exec(before) : null;
      const emoji = shortcode ? emojiFor(shortcode[1] ?? "") : undefined;
      if (shortcode && emoji !== undefined) {
        selectRangeOffsets(ce, before.length - shortcode[0].length, before.length);
        insertHtmlAtCaret(escapeHtml(emoji));
        syncOne(b);
      }
      if (data && /[`*~_$\]]/.test(data)) {
        const rules: [RegExp, string][] = [
          [/\[\^([^\]\s]+)\]$/, "sup"],
          [/(?:^|[^\\$])\$([^\s$](?:[^$]*[^\s$])?)\$$/, "var"],
          [/`([^`]+)`$/, "code"],
          [/\*\*([^*]+)\*\*$/, "b"],
          [/~~([^~]+)~~$/, "s"],
          [/(?:^|[^*])\*([^*\s][^*]*)\*$/, "i"],
          [/(?:^|[^_\w])_([^_\s][^_]*)_$/, "i"],
        ];
        for (const [re, tag] of rules) {
          const m = re.exec(before);
          if (!m) continue;
          const whole = m[0].replace(/^[^`*~_$[]/, "");
          selectRangeOffsets(ce, before.length - whole.length, before.length);
          insertHtmlAtCaret(`<${tag}>${escapeHtml(m[1] ?? "")}</${tag}>`, true);
          syncOne(b);
          break;
        }
      }
    } else if (slash) updateSlash();
    placeholders();
    changed();
  }
  function enterKey(
    b: Block,
    ce: HTMLElement,
    e: { preventDefault: () => void; shiftKey: boolean },
    c?: CaretInfo,
  ) {
    const caret = c ?? caretInfo(ce) ?? { start: 0, end: 0, collapsed: true, len: 0 };
    if (isLiteral(b)) {
      e.preventDefault();
      syncAll();
      pushHist();
      endBurst();
      insertNewlineInCode(ce);
      return;
    }
    if (e.shiftKey) {
      e.preventDefault();
      exec("insertLineBreak");
      return;
    }
    e.preventDefault();
    if (LIST_TYPES.has(b.type) && isEmpty(b)) {
      edit(() => {
        if (b.lvl) b.lvl -= 1;
        else b.type = "p";
        return { id: b.id, offset: 0 };
      });
      return;
    }
    if ((b.type === "quote" || b.type === "callout") && isEmpty(b)) {
      convert(b, "p");
      return;
    }
    const nextType: BlockType = LIST_TYPES.has(b.type) ? b.type : "p";
    if (caret.collapsed && caret.start === 0 && caret.len > 0) {
      const nb = makeBlock(nextType, "", { lvl: LIST_TYPES.has(b.type) ? b.lvl : 0 });
      edit(() => {
        blocks.splice(idx(b.id), 0, nb);
        return { id: b.id, offset: 0 };
      });
      return;
    }
    syncAll();
    pushHist();
    endBurst();
    const { before, after } = splitAtCaret(ce);
    b.html = before;
    const nb = makeBlock(nextType, after, { lvl: INDENTABLE_TYPES.has(nextType) ? b.lvl : 0 });
    blocks.splice(idx(b.id) + 1, 0, nb);
    render({ id: nb.id, offset: 0 });
    changed();
  }
  function onKeyDown(e: KeyboardEvent) {
    if (foreign(e.target)) return;
    if (
      options.inDialog === true &&
      ((e.key === "Enter" && isMod(e)) ||
        (e.key === "Escape" &&
          slash === null &&
          selected.size === 0 &&
          fmt?.dataset["mode"] !== "link"))
    )
      return;
    hideAll();
    const cell = closestIn(e.target, ".cell");
    if (cell) {
      onCellKey(e, cell);
      return;
    }
    const cap = closestIn(e.target, ".cap");
    if (cap) {
      const b = blockOf(cap);
      if (!b) return;
      if (e.key === "Enter") {
        e.preventDefault();
        insertAfter(b.id, makeBlock("p"));
      }
      if (e.key === "Escape") {
        cap.blur();
        blockMode([b.id]);
      }
      return;
    }
    const key = e.key.toLowerCase();
    if (key === "z" && isMod(e)) {
      e.preventDefault();
      if (e.shiftKey) redo();
      else undo();
      return;
    }
    if (key === "y" && isMod(e)) {
      e.preventDefault();
      redo();
      return;
    }
    if (selected.size) {
      onBlockKey(e);
      return;
    }
    if (slash) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const n = slash.list.length;
        if (n) {
          slash.on = (slash.on + (e.key === "ArrowDown" ? 1 : -1) + n) % n;
          drawSlash();
        }
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        if (slash.list.length) chooseSlash(slash.list[slash.on]);
        else closePops();
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        closePops();
        return;
      }
    }
    if (fmt?.dataset["mode"] === "link") return;
    const ce = curCe();
    const b = ce && blockOf(ce);
    // ⌘B, ⌘I, ⌘U: applied here because a native window has no Format menu to send them.
    if (b && isMod(e) && !e.shiftKey && !e.altKey && (key === "b" || key === "i" || key === "u")) {
      e.preventDefault();
      if (!isLiteral(b)) applyFmt(key);
      return;
    }
    // ⌘A: first the block's text, then every block
    if (isMod(e) && !e.shiftKey && !e.altKey && key === "a") {
      e.preventDefault();
      const info = rangeInfo();
      if (!ce || isCross(info)) {
        selectAllBlocks();
        return;
      }
      const c = caretInfo(ce);
      if (!c || c.len === 0 || (c.start === 0 && c.end >= c.len)) {
        selectAllBlocks();
        return;
      }
      const r = document.createRange();
      r.selectNodeContents(ce);
      const s = selection();
      s?.removeAllRanges();
      s?.addRange(r);
      return;
    }
    // a selection that spans blocks
    const info = rangeInfo();
    if (isCross(info)) {
      if (e.key === "Backspace" || e.key === "Delete") {
        e.preventDefault();
        deleteRange(info);
        return;
      }
      if (e.key === "Enter" && !e.isComposing) {
        e.preventDefault();
        const f = deleteRange(info);
        const nb = byId(f.id);
        const nce = nb && ceOf(nb.id);
        if (nb && nce && TEXT_TYPES.has(nb.type))
          enterKey(nb, nce, { preventDefault: () => undefined, shiftKey: e.shiftKey });
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        blockMode(blocks.slice(info.si, info.ei + 1).map((x) => x.id));
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        edit(() => {
          blocks.slice(info.si, info.ei + 1).forEach((x) => {
            if (INDENTABLE_TYPES.has(x.type))
              x.lvl = Math.max(0, Math.min(5, x.lvl + (e.shiftKey ? -1 : 1)));
          });
          return "none";
        });
        selectInfo(info);
        return;
      }
      if (isMod(e) && !e.altKey) {
        if (key === "e") {
          e.preventDefault();
          applyFmtKey("code");
          return;
        }
        if (key === "h" && e.shiftKey) {
          e.preventDefault();
          applyFmtKey("mark");
          return;
        }
        if ((key === "s" || key === "x") && e.shiftKey) {
          e.preventDefault();
          applyFmtKey("s");
          return;
        }
        if (key === "k") {
          e.preventDefault();
          showFmt();
          linkMode();
          return;
        }
      }
      return; // typing is handled in beforeinput; shift+arrows extend natively
    }
    if (!ce || !b) return;
    const c = caretInfo(ce) ?? { start: 0, end: 0, collapsed: true, len: 0 };
    if (isMod(e) && !e.altKey) {
      if (key === "e" && b.type !== "code") {
        e.preventDefault();
        if (!c.collapsed) applyFmtKey("code");
        return;
      }
      if (key === "h" && e.shiftKey) {
        e.preventDefault();
        if (!c.collapsed) applyFmtKey("mark");
        return;
      }
      if ((key === "s" || key === "x") && e.shiftKey) {
        e.preventDefault();
        applyFmtKey("s");
        return;
      }
      if (key === "k") {
        e.preventDefault();
        if (!c.collapsed) {
          showFmt();
          linkMode();
        }
        return;
      }
      if (key === "d" && !e.shiftKey) {
        e.preventDefault();
        duplicate(new Set([b.id]));
        return;
      }
      if ((e.key === "ArrowUp" || e.key === "ArrowDown") && e.shiftKey) {
        e.preventDefault();
        moveBlocks(new Set([b.id]), e.key === "ArrowUp" ? -1 : 1);
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        if (b.type === "todo")
          edit(() => {
            b.checked = !b.checked;
            return { id: b.id, offset: c.start };
          });
        else insertAfter(b.id, makeBlock("p"));
        return;
      }
    }
    if (isMod(e) && e.altKey && /^Digit[0-9]$/.test(e.code)) {
      const t = TYPES.find((x) => x.sc === e.code.slice(5));
      if (t) {
        e.preventDefault();
        convert(b, t.type);
      }
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      blockMode([b.id]);
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      if (isLiteral(b)) {
        if (!e.shiftKey) insertHtmlAtCaret("  ");
        syncOne(b);
        paintCode(b);
        changed();
        return;
      }
      if (INDENTABLE_TYPES.has(b.type)) setLvl(b, e.shiftKey ? -1 : 1);
      return;
    }
    if (e.key === "Enter") {
      if (e.isComposing) return;
      enterKey(b, ce, e, c);
      return;
    }
    if (e.key === "Backspace" && c.collapsed && c.start === 0 && !isMod(e)) {
      e.preventDefault();
      backspaceAtStart(b);
      return;
    }
    if (e.key === "Delete" && c.collapsed && c.start === c.len) {
      e.preventDefault();
      deleteAtEnd(b);
      return;
    }
    if (
      (e.key === "ArrowUp" || e.key === "ArrowDown") &&
      !e.shiftKey &&
      !e.altKey &&
      !isMod(e) &&
      c.collapsed
    ) {
      const dir = e.key === "ArrowUp" ? -1 : 1;
      if (lineEdge(ce, dir) && moveToBlock(b.id, dir, caretRect(ce).left)) e.preventDefault();
      return;
    }
    if (e.key === "ArrowLeft" && c.collapsed && c.start === 0 && !e.shiftKey) {
      let i = idx(b.id) - 1;
      while (i >= 0 && !TEXT_TYPES.has(at(i)?.type ?? "divider")) i -= 1;
      e.preventDefault();
      const target = at(i);
      if (target) setCaret(ceOf(target.id), "end");
      return;
    }
    if (e.key === "ArrowRight" && c.collapsed && c.start === c.len && !e.shiftKey) {
      let i = idx(b.id) + 1;
      while (i < blocks.length && !TEXT_TYPES.has(at(i)?.type ?? "divider")) i += 1;
      e.preventDefault();
      const target = at(i);
      if (target) setCaret(ceOf(target.id), 0);
    }
  }
  // keys while whole blocks are selected
  function onBlockKey(e: KeyboardEvent) {
    const ids = blocks.filter((b) => selected.has(b.id)).map((b) => b.id);
    const firstId = ids[0];
    const lastId = ids[ids.length - 1];
    if (firstId === undefined || lastId === undefined) {
      selected.clear();
      return;
    }
    const first = idx(firstId);
    const last = idx(lastId);
    const key = e.key.toLowerCase();
    if (isMod(e) && key === "a") {
      e.preventDefault();
      selectAllBlocks();
      return;
    }
    if (isMod(e) && (key === "c" || key === "x")) return; // copy/cut events
    if (e.key === "Backspace" || e.key === "Delete") {
      e.preventDefault();
      removeBlocks(new Set(selected));
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      selected.clear();
      selClasses();
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      const b = at(first);
      selected.clear();
      selClasses();
      if (b && TEXT_TYPES.has(b.type)) setCaret(ceOf(b.id), "end");
      else if (b?.type === "image" && !b.src) openImgPicker(b.id);
      return;
    }
    if (isMod(e) && !e.shiftKey && key === "d") {
      e.preventDefault();
      duplicate(new Set(selected));
      return;
    }
    if (isMod(e) && e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      moveBlocks(new Set(selected), e.key === "ArrowUp" ? -1 : 1);
      return;
    }
    if (isMod(e) && e.altKey && /^Digit[0-9]$/.test(e.code)) {
      const t = TYPES.find((x) => x.sc === e.code.slice(5));
      if (t && TEXT_TYPES.has(t.type)) {
        e.preventDefault();
        const sel = [...selected];
        edit(() => {
          sel.forEach((i) => {
            const b = byId(i);
            if (b && TEXT_TYPES.has(b.type)) turnInto(b, t.type);
          });
          selected = new Set(sel);
          return "none";
        });
        focusRoot();
      }
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      const sel = [...selected];
      edit(() => {
        sel.forEach((i) => {
          const b = byId(i);
          if (b && INDENTABLE_TYPES.has(b.type))
            b.lvl = Math.max(0, Math.min(5, b.lvl + (e.shiftKey ? -1 : 1)));
        });
        selected = new Set(sel);
        return "none";
      });
      focusRoot();
      return;
    }
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      const dir = e.key === "ArrowUp" ? -1 : 1;
      if (e.shiftKey) {
        const t = at(dir < 0 ? first - 1 : last + 1);
        if (t) selected.add(t.id);
      } else {
        const t = at(Math.max(0, Math.min(blocks.length - 1, (dir < 0 ? first : last) + dir)));
        if (t) selected = new Set([t.id]);
      }
      selClasses();
      const lastSelected = [...selected].pop();
      if (lastSelected) blkEl(lastSelected)?.scrollIntoView({ block: "nearest" });
      return;
    }
    if (e.key.length === 1 && !isMod(e)) e.preventDefault();
  }
  function onClick(e: MouseEvent) {
    if (foreign(e.target)) return;
    if (e.detail >= 3) onMultiClick(e);
    const t = closestIn(e.target, "[data-ed]");
    const b = blockOf(e.target);
    if (e.target === root) {
      // click below the last block (not the end of a drag-select)
      const last = at(blocks.length - 1);
      const lastEl = last && blkEl(last.id);
      if (!last || !lastEl) return;
      if (e.clientY < lastEl.getBoundingClientRect().bottom || !selection()?.isCollapsed) return;
      if (last.type === "p" && isEmpty(last)) setCaret(ceOf(last.id), 0);
      else insertAfter(last.id, makeBlock("p"));
      return;
    }
    // Raw HTML isn't edited in place, so its links open on a plain click.
    const rawLink = closestIn(e.target, ".raw-html a");
    if (rawLink instanceof HTMLAnchorElement) {
      e.preventDefault();
      void backend.openUrl(rawLink.href);
      return;
    }
    const link = closestIn(e.target, ".ce a, .cell a, .cap a");
    if (link instanceof HTMLAnchorElement && isMod(e)) {
      e.preventDefault();
      void backend.openUrl(link.href);
      return;
    }
    if (!t || !b) {
      if (!closestIn(e.target, ".ce") && selected.size && !e.shiftKey) {
        selected.clear();
        selClasses();
      }
      return;
    }
    const k = t.dataset["ed"];
    if (k === "check")
      edit(() => {
        b.checked = !b.checked;
        return "none";
      });
    if (k === "emoji")
      edit(() => {
        const at = CALLOUT_EMOJI.findIndex((x) => x === b.emoji);
        b.emoji = CALLOUT_EMOJI[(at + 1) % CALLOUT_EMOJI.length] ?? "💡";
        return "none";
      });
    if (k === "lang") openLangMenu(b, t.getBoundingClientRect());
    if (k === "toggle")
      edit(() => {
        b.open = !b.open;
        return "none";
      });
    if (k?.startsWith("row") || k?.startsWith("col") || k?.startsWith("al-")) tableAction(b, k);
    if (k === "imgpick" || k === "imgreplace") openImgPicker(b.id);
    if (k === "imgopen" && isLinkedImage(b.src)) void backend.openUrl(b.src);
    if (k === "imgsel") blockMode(e.shiftKey ? [...selected, b.id] : [b.id]);
    if (k === "imgfull") {
      edit(() => {
        b.width = b.width < 100 ? 100 : 60;
        selected = new Set([b.id]);
        return "none";
      });
      focusRoot();
    }
    if (k === "imgdel") removeBlocks(new Set([b.id]));
  }
  /* Double-click a word, then double-click it again: the whole block's text. Triple-click: the block's text only. */
  function selectBlockText(ce: HTMLElement) {
    const r = document.createRange();
    r.selectNodeContents(ce);
    const s = selection();
    s?.removeAllRanges();
    s?.addRange(r);
  }
  function notePreSel(e: MouseEvent) {
    if (e.detail !== 1) return;
    preSel = null;
    const s = selection();
    if (!s?.rangeCount || s.isCollapsed) return;
    const r = s.getRangeAt(0);
    const ce = closestIn(r.startContainer, ".ce");
    if (!ce || !root.contains(ce) || !ce.contains(r.endContainer)) return;
    if (
      [...r.getClientRects()].some(
        (q) =>
          e.clientX >= q.left - 1 &&
          e.clientX <= q.right + 1 &&
          e.clientY >= q.top - 1 &&
          e.clientY <= q.bottom + 1,
      )
    )
      preSel = ce;
  }
  function onDblClick() {
    const ce = curCe();
    if (ce && preSel === ce) selectBlockText(ce);
    preSel = null;
  }
  function onMultiClick(e: MouseEvent) {
    if (e.detail < 3) return;
    const t = closestIn(e.target, ".ce");
    const ce = t && root.contains(t) ? t : curCe();
    if (ce) {
      e.preventDefault();
      selectBlockText(ce);
    }
  }
  function onMouseDownRoot(e: MouseEvent) {
    if (foreign(e.target)) return;
    // The table's buttons act on the focused cell, so they mustn't take focus.
    if (closestIn(e.target, ".tbar, .tg")) e.preventDefault();
    notePreSel(e);
    if (e.detail >= 3) {
      onMultiClick(e);
      return;
    }
    const b = blockOf(e.target);
    if (!b) return;
    // click on a divider selects it
    if (b.type === "divider") {
      e.preventDefault();
      blockMode(e.shiftKey ? [...selected, b.id] : [b.id]);
      return;
    }
    if (selected.size && closestIn(e.target, ".ce") && !e.shiftKey) {
      selected.clear();
      selClasses();
    }
    // shift-click on a block while blocks are selected extends the block selection
    if (selected.size && e.shiftKey) {
      e.preventDefault();
      const positions = blocks.filter((x) => selected.has(x.id)).map((x) => idx(x.id));
      const a = Math.min(...positions, idx(b.id));
      const z = Math.max(...positions, idx(b.id));
      blockMode(blocks.slice(a, z + 1).map((x) => x.id));
    }
  }
  function onPointerDown(e: PointerEvent) {
    const handleEl = closestIn(e.target, "[data-ed=rz]");
    const fig = closestIn(e.target, ".fig");
    const b = blockOf(e.target);
    if (!handleEl || !fig || !b) return;
    e.preventDefault();
    const box = fig.parentElement?.getBoundingClientRect();
    if (!box) return;
    const startWidth = fig.getBoundingClientRect().width;
    const startX = e.clientX;
    const side = handleEl.dataset["side"];
    syncAll();
    pushHist();
    endBurst();
    fig.classList.add("resizing");
    handleEl.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      const dx = (ev.clientX - startX) * (side === "r" ? 1 : -1) * 2;
      const w = Math.max(80, Math.min(box.width, startWidth + dx));
      fig.style.width = `${((w / box.width) * 100).toFixed(2)}%`;
    };
    const up = () => {
      handleEl.removeEventListener("pointermove", move);
      handleEl.removeEventListener("pointerup", up);
      fig.classList.remove("resizing");
      b.width = Math.round(Number.parseFloat(fig.style.width));
      changed();
    };
    handleEl.addEventListener("pointermove", move);
    handleEl.addEventListener("pointerup", up);
  }
  function onPaste(e: ClipboardEvent) {
    if (foreign(e.target)) return;
    const dt = e.clipboardData;
    if (!dt) return;
    const text = dt.getData("text/plain");
    const html = dt.getData("text/html");
    if (closestIn(e.target, ".cell")) {
      e.preventDefault();
      insertHtmlAtCaret(escapeHtml(text.replace(/\s+/g, " ")));
      const b = blockOf(e.target);
      if (b) syncOne(b);
      changed();
      return;
    }
    if (selected.size) {
      // whole blocks selected: the clipboard replaces them
      e.preventDefault();
      const ids = new Set(selected);
      const start = Math.min(...[...ids].map(idx));
      const semantic =
        html && /<(h[1-6]|ul|ol|li|p|pre|blockquote|strong|b|em|i|a|img)[\s>]/i.test(html);
      const looksMd = /(^|\n)\s*(#{1,6}\s|[-*+]\s|\d+[.)]\s|>\s|```|\[[ xX]?\]\s)/.test(text);
      let parsed = pasteBlocks(
        text,
        html,
        Boolean(semantic) && !(looksMd && !/<(h[1-6]|ul|ol|li)[\s>]/i.test(html)),
      );
      if (!parsed.length && IMAGE_URL.test(text.trim()))
        parsed = [makeBlock("image", "", { src: text.trim() })];
      const lastNew = parsed[parsed.length - 1];
      if (!lastNew) return;
      edit(() => {
        blocks = blocks.filter((x) => !ids.has(x.id));
        blocks.splice(start, 0, ...parsed);
        if (!TEXT_TYPES.has(lastNew.type) && !at(start + parsed.length))
          blocks.push(makeBlock("p"));
        selected.clear();
        return TEXT_TYPES.has(lastNew.type) ? { id: lastNew.id, offset: "end" } : "none";
      });
      return;
    }
    const capEl = closestIn(e.target, ".cap");
    const info = capEl ? null : rangeInfo();
    if (isCross(info)) deleteRange(info);
    const ce = capEl ?? curCe();
    const b = ce && blockOf(ce);
    if (!ce || !b) return;
    if (capEl) {
      e.preventDefault();
      exec("insertText", text.replace(/\s+/g, " "));
      return;
    }
    if (isLiteral(b)) {
      // As plain text, without the browser's insertText: WebKit splits it into line elements.
      e.preventDefault();
      syncAll();
      pushHist();
      endBurst();
      insertHtmlAtCaret(escapeHtml(text.replace(/\r\n?/g, "\n")));
      syncOne(b);
      paintCode(b);
      if (b.type === "math") repaintSoon(b);
      changed();
      return;
    }
    const c = caretInfo(ce);
    if (/^https?:\/\/\S+$/.test(text.trim()) && c && !c.collapsed) {
      e.preventDefault();
      syncAll();
      pushHist();
      exec("createLink", text.trim());
      ce.querySelectorAll("a").forEach((x) => {
        x.target = "_blank";
        x.rel = "noopener";
      });
      syncOne(b);
      changed();
      return;
    }
    if (IMAGE_URL.test(text.trim())) {
      e.preventDefault();
      syncAll();
      const empty = isEmpty(b) && b.type === "p";
      const target = idx(b.id) + (empty ? 0 : 1);
      edit(() => {
        if (empty) blocks.splice(idx(b.id), 1);
        const nb = makeBlock("image", "", { src: text.trim() });
        blocks.splice(target, 0, nb);
        if (!at(target + 1)) blocks.push(makeBlock("p"));
        selected = new Set([nb.id]);
        return "none";
      });
      focusRoot();
      return;
    }
    // Code editors (VS Code, terminals) put raw markdown in styled divs/spans; treat that as markdown text
    const semantic =
      html && /<(h[1-6]|ul|ol|li|strong|b|em|i|a|pre|blockquote|table|img)[\s>]/i.test(html);
    const looksMd =
      /(^|\n)\s*(#{1,6}\s|[-*+]\s|\d+[.)]\s|>\s|```|\[[ xX]?\]\s)|\*\*[^*]+\*\*|`[^`]+`|\[[^\]]+\]\(https?:/.test(
        text,
      );
    const parsed = pasteBlocks(
      text,
      html,
      Boolean(semantic) && !(looksMd && !/<(h[1-6]|ul|ol|li)[\s>]/i.test(html)),
    );
    e.preventDefault();
    const only = parsed[0];
    const lastNew = parsed[parsed.length - 1];
    if (!only || !lastNew) return;
    if (
      parsed.length === 1 &&
      TEXT_TYPES.has(only.type) &&
      (only.type === "p" || only.type === b.type)
    ) {
      syncAll();
      pushHist();
      endBurst();
      insertHtmlAtCaret(only.html || escapeHtml(text));
      syncOne(b);
      changed();
      return;
    }
    syncAll();
    pushHist();
    endBurst();
    const { before, after } = splitAtCaret(ce);
    b.html = before;
    const i = idx(b.id);
    if (!before && b.type === "p") {
      // The pasted blocks take the paragraph's place, and its hidden comments.
      only.hidden = joinHidden(ownLine(b.hidden), only.hidden);
      blocks.splice(i, 1, ...parsed);
    } else blocks.splice(i + 1, 0, ...parsed);
    if (after) {
      if (TEXT_TYPES.has(lastNew.type) && !isLiteral(lastNew))
        lastNew.html = clean(lastNew.html + after);
      else blocks.splice(idx(lastNew.id) + 1, 0, makeBlock("p", after));
    }
    if (!TEXT_TYPES.has(lastNew.type) && at(blocks.length - 1)?.id === lastNew.id)
      blocks.push(makeBlock("p"));
    render(
      TEXT_TYPES.has(lastNew.type)
        ? { id: lastNew.id, offset: plainText(lastNew.html).length - plainText(after).length }
        : "none",
    );
    changed();
  }
  /** The index to insert before, and the y of the line between blocks. */
  function gapAt(y: number): { i: number; y: number } {
    const els = [...root.querySelectorAll<HTMLElement>(":scope > .blk")];
    const rr = root.getBoundingClientRect();
    for (let k = 0; k < els.length; k += 1) {
      const r = els[k]?.getBoundingClientRect();
      if (r && y < r.top + r.height / 2) {
        const p = k ? (els[k - 1]?.getBoundingClientRect().bottom ?? r.top - 8) : r.top - 8;
        return { i: k, y: (p + r.top) / 2 - rr.top - 1 };
      }
    }
    const last = els[els.length - 1]?.getBoundingClientRect();
    return { i: els.length, y: (last?.bottom ?? rr.top) - rr.top + 4 };
  }
  // fixed and above everything (including the drag ghost), so you can always see where the drop lands
  function showDrop(g: { y: number }) {
    dropLine ??= document.createElement("div");
    dropLine.className = "dropline";
    if (!document.body.contains(dropLine)) document.body.appendChild(dropLine);
    const rr = root.getBoundingClientRect();
    dropLine.style.cssText = `top:${String(rr.top + g.y)}px;left:${String(rr.left)}px;width:${String(rr.width)}px`;
  }
  function hideDrop() {
    dropLine?.remove();
  }
  function onDrop(e: DragEvent) {
    hideDrop();
    const t = e.dataTransfer?.getData("text/plain");
    if (!t) return;
    e.preventDefault();
    const p = caretRangeAt(e.clientX, e.clientY);
    if (p && blockOf(p.startContainer)) {
      const s = selection();
      s?.removeAllRanges();
      s?.addRange(p);
      exec("insertText", t);
    }
  }

  /* ---------- gutter handle + drag to reorder ---------- */
  const handle = document.createElement("div");
  handle.className = "bh";
  handle.innerHTML =
    `<button type="button" data-h="add" title="Click to add below\nAlt-click to add above" aria-label="Add block"><svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg></button>` +
    `<button type="button" data-h="grip" class="grip" title="Drag to move\nClick to open menu" aria-label="Block menu"><svg width="10" height="16" viewBox="0 0 10 16" fill="currentColor"><circle cx="2.5" cy="3" r="1.4"/><circle cx="7.5" cy="3" r="1.4"/><circle cx="2.5" cy="8" r="1.4"/><circle cx="7.5" cy="8" r="1.4"/><circle cx="2.5" cy="13" r="1.4"/><circle cx="7.5" cy="13" r="1.4"/></svg></button>`;
  host.appendChild(handle);
  handle.addEventListener("mousedown", (e) => {
    e.preventDefault();
  });
  handle.querySelector("[data-h=add]")?.addEventListener("click", (e) => {
    const b = hover === null ? undefined : byId(hover);
    if (!b) return;
    const alt = e instanceof MouseEvent && e.altKey;
    if (b.type === "p" && isEmpty(b) && !alt) {
      selected.clear();
      selClasses();
      setCaret(ceOf(b.id), 0);
      exec("insertText", "/");
      return;
    }
    const nb = makeBlock("p");
    edit(() => {
      blocks.splice(idx(b.id) + (alt ? 0 : 1), 0, nb);
      return { id: nb.id, offset: 0 };
    });
    exec("insertText", "/");
  });
  const grip = handle.querySelector<HTMLElement>("[data-h=grip]");
  grip?.addEventListener("pointerdown", (e) => {
    if (hover === null || e.button !== 0) return;
    const id = hover;
    const sx = e.clientX;
    const sy = e.clientY;
    let moved = false;
    grip.setPointerCapture(e.pointerId);
    const ids = selected.has(id) ? new Set(selected) : new Set([id]);
    let ghost: HTMLElement | null = null;
    let gap: { i: number; y: number } | null = null;
    let off = { x: 0, y: 0 };
    let cancelled = false;
    const order = blocks.map((b) => b.id).filter((i) => ids.has(i));
    const first = idx(order[0] ?? id);
    const last = idx(order[order.length - 1] ?? id);
    const contiguous = last - first + 1 === order.length;
    const start = () => {
      moved = true;
      dragging = true;
      closePops();
      hideFmtForce();
      hideHandle();
      document.documentElement.dataset["blockdrag"] = "";
      selection()?.removeAllRanges();
      selected = ids;
      selClasses();
      ids.forEach((i) => blkEl(i)?.classList.add("dragging"));
      // the ghost is a picture of the blocks themselves, held where you grabbed them
      const fr = blkEl(order[0] ?? id)?.getBoundingClientRect();
      if (!fr) return;
      off = { x: sx - fr.left, y: sy - fr.top };
      ghost = document.createElement("div");
      ghost.className = "dragghost";
      ghost.style.width = `${String(fr.width)}px`;
      const holder = ghost;
      order.slice(0, 4).forEach((i) => {
        const c = blkEl(i)?.cloneNode(true);
        if (!(c instanceof HTMLElement)) return;
        c.classList.remove("dragging", "sel", "hover");
        c.removeAttribute("data-id");
        c.querySelectorAll("[contenteditable]").forEach((x) => {
          x.removeAttribute("contenteditable");
        });
        holder.appendChild(c);
      });
      if (order.length > 4) {
        const m = document.createElement("div");
        m.className = "dragmore";
        m.textContent = `+${String(order.length - 4)} more`;
        holder.appendChild(m);
      }
      document.body.appendChild(holder);
    };
    const move = (ev: PointerEvent) => {
      if (cancelled) return;
      if (!moved && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 4) return;
      if (!moved) start();
      if (ghost)
        ghost.style.transform = `translate(${String(ev.clientX - off.x)}px, ${String(ev.clientY - off.y)}px)`;
      gap = gapAt(ev.clientY);
      // dropping where the blocks already are does nothing, so don't promise it
      if (contiguous && gap.i >= first && gap.i <= last + 1) {
        gap = null;
        hideDrop();
      } else showDrop(gap);
      const scroller = options.scrollArea;
      if (scroller) {
        const r = scroller.getBoundingClientRect();
        if (ev.clientY < r.top + 48) scroller.scrollTop -= 14;
        if (ev.clientY > r.bottom - 48) scroller.scrollTop += 14;
      }
    };
    const finish = () => {
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", up);
      grip.removeEventListener("pointercancel", up);
      stopListeningForEscape();
      delete document.documentElement.dataset["blockdrag"];
      dragging = false;
      hideDrop();
      ghost?.remove();
    };
    const up = () => {
      if (cancelled) return;
      finish();
      const b = byId(id);
      if (!moved) {
        if (!b) return;
        blockMode([...ids]);
        const r = grip.getBoundingClientRect();
        openBlockMenu(b, r);
        return;
      }
      if (gap) {
        moveTo(ids, gap.i);
        ids.forEach((i) => {
          const el = blkEl(i);
          if (el) {
            el.classList.add("landed");
            window.setTimeout(() => {
              el.classList.remove("landed");
            }, 700);
          }
        });
      } else render();
      focusRoot();
    };
    const escape = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || !moved) return;
      ev.preventDefault();
      ev.stopPropagation();
      cancelled = true;
      finish();
      render();
    };
    const stopListeningForEscape = listenForGlobalKeydown(document, escape, true);
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", up);
    grip.addEventListener("pointercancel", up);
  });
  function hideHandle() {
    handle.classList.remove("show");
  }
  function hideAll() {
    hideHandle();
  }
  // The latest pointer position, handled once per frame.
  let hoverEvent: MouseEvent | null = null;
  let hoverFrame = 0;
  function onHoverMove(e: MouseEvent) {
    hoverEvent = e;
    if (hoverFrame) return;
    hoverFrame = requestAnimationFrame(() => {
      hoverFrame = 0;
      const latest = hoverEvent;
      hoverEvent = null;
      if (latest) onHover(latest);
    });
  }
  function onHoverLeave() {
    cancelAnimationFrame(hoverFrame);
    hoverFrame = 0;
    hoverEvent = null;
    hideAll();
  }
  /** The block at a height on screen: the one under the pointer, or found by halving. */
  function blockAtY(target: EventTarget | null, y: number): HTMLElement | null {
    const under = closestIn(target, ".blk");
    if (under?.parentElement === root) return under;
    const els = root.children;
    let lo = 0;
    let hi = els.length - 1;
    while (lo <= hi) {
      const mid = Math.floor((lo + hi) / 2);
      const el = els.item(mid);
      if (!(el instanceof HTMLElement)) return null;
      const r = el.getBoundingClientRect();
      if (y < r.top - 2) hi = mid - 1;
      else if (y > r.bottom + 2) lo = mid + 1;
      else return el;
    }
    return null;
  }
  function onHover(e: MouseEvent) {
    if (dragging) return;
    if (foreign(e.target)) {
      hideAll();
      return;
    }
    if (!root.firstElementChild) return;
    const rr = root.getBoundingClientRect();
    const hr = host.getBoundingClientRect();
    if (e.clientX < rr.left - 70 || e.clientX > rr.right + 20) {
      hideAll();
      return;
    }
    const hit = blockAtY(e.target, e.clientY);
    const b = hit && byId(hit.dataset["id"] ?? "");
    if (!hit || !b) {
      hideHandle();
      return;
    }
    hover = b.id;
    const ce = hit.querySelector(".ce");
    const r = hit.getBoundingClientRect();
    let top: number;
    // A code block's handle sits at its top edge, by the language label.
    if (ce && !isLiteral(b) && b.type !== "toggle") {
      const cr = ce.getBoundingClientRect();
      const pt = Number.parseFloat(getComputedStyle(ce).paddingTop) || 0;
      top = cr.top - hr.top + pt + (lineHeightOf(ce) - 24) / 2;
    } else top = r.top - hr.top + (b.type === "divider" ? (r.height - 24) / 2 : 6);
    handle.style.top = `${String(top)}px`;
    handle.style.left = `${String(rr.left - hr.left - 48 + (INDENTABLE_TYPES.has(b.type) ? b.lvl * 24 : 0))}px`;
    handle.classList.add("show");
  }

  /** The doc writing itself in, after a replace: blocks drop in, the first paragraph streams. */
  async function writeIn(from = 0) {
    writing = true;
    try {
      await writeInSteps(from);
    } finally {
      writing = false;
      root.contentEditable = "true";
    }
  }
  async function writeInSteps(from: number) {
    const els = [...root.querySelectorAll<HTMLElement>(":scope > .blk")].slice(from, from + 40);
    const stream = els.find(
      (el) =>
        el.classList.contains("t-p") && (el.querySelector(".ce")?.textContent ?? "").trim() !== "",
    );
    root.contentEditable = "false";
    els.forEach((el) => {
      if (el !== stream) el.classList.add("pre-drop");
    });
    const drop = async (list: HTMLElement[]) => {
      for (const el of list) {
        el.classList.remove("pre-drop");
        el.classList.add("drop-in");
        window.setTimeout(() => {
          el.classList.remove("drop-in");
        }, 700);
        await sleep(70);
      }
    };
    const at = stream ? els.indexOf(stream) : els.length;
    await drop(els.slice(0, at));
    const ce = stream?.querySelector<HTMLElement>(".ce");
    if (stream && ce) {
      const full = ce.innerHTML;
      const words = ce.textContent.split(/(\s+)/);
      stream.classList.add("ai-writing");
      const caret = document.createElement("span");
      caret.className = "ai-caret";
      caret.setAttribute("aria-hidden", "true");
      let text = "";
      let shown = 0;
      for (const word of words) {
        text += word;
        if (!word.trim()) continue;
        shown += 1;
        // Long paragraphs speed up, so the whole write-in stays brief.
        if (shown > 60 && shown % 6 !== 0) continue;
        ce.textContent = text;
        ce.appendChild(caret);
        await sleep(22 + Math.random() * 28);
      }
      await sleep(160);
      ce.innerHTML = full;
      stream.classList.remove("ai-writing");
      stream.classList.add("ai-settle");
      window.setTimeout(() => {
        stream.classList.remove("ai-settle");
      }, 900);
    }
    await drop(els.slice(at + 1));
    root.contentEditable = "true";
  }

  /** Changed blocks writing themselves in, in order: text word by word, the rest dropping in. */
  async function typeIn(ids: readonly string[]) {
    const mine = generation;
    const els = ids.flatMap((id) => {
      const el = blkEl(id);
      return el ? [el] : [];
    });
    if (els.length === 0) return;
    const textOf = (el: HTMLElement) => {
      const b = byId(el.dataset["id"] ?? "");
      return b && TEXT_TYPES.has(b.type) && !isLiteral(b)
        ? el.querySelector<HTMLElement>(":scope > .row-in > .ce")
        : null;
    };
    const wordsOf = (el: HTMLElement) => (textOf(el)?.textContent ?? "").split(/(\s+)/);
    // However long the edit, it writes in within a few seconds.
    const total = els.reduce((sum, el) => sum + wordsOf(el).filter((w) => w.trim()).length, 0);
    const step = Math.max(1, Math.ceil(total / 150));
    writing = true;
    root.contentEditable = "false";
    els.forEach((el) => {
      el.classList.add("pre-drop");
    });
    try {
      for (const el of els) {
        if (mine !== generation) return;
        el.classList.remove("pre-drop");
        el.scrollIntoView({ block: "nearest", behavior: "smooth" });
        const ce = textOf(el);
        const words = wordsOf(el);
        if (!ce || words.every((w) => !w.trim())) {
          el.classList.add("drop-in");
          window.setTimeout(() => {
            el.classList.remove("drop-in");
          }, 700);
          await sleep(70);
          continue;
        }
        const full = ce.innerHTML;
        const caret = document.createElement("span");
        caret.className = "ai-caret";
        caret.setAttribute("aria-hidden", "true");
        el.classList.add("ai-writing");
        let text = "";
        let shown = 0;
        for (const word of words) {
          text += word;
          if (!word.trim()) continue;
          shown += 1;
          if (shown % step !== 0) continue;
          ce.textContent = text;
          ce.appendChild(caret);
          await sleep(18 + Math.random() * 22);
          if (mine !== generation) {
            ce.innerHTML = full;
            return;
          }
        }
        ce.innerHTML = full;
        el.classList.remove("ai-writing");
        el.classList.add("ai-settle");
        window.setTimeout(() => {
          el.classList.remove("ai-settle");
        }, 900);
      }
    } finally {
      els.forEach((el) => {
        el.classList.remove("pre-drop", "ai-writing");
      });
      if (mine === generation) {
        writing = false;
        root.contentEditable = "true";
      }
    }
  }

  /* ---------- wiring ---------- */
  const listen = <K extends keyof DocumentEventMap>(
    target: Document,
    type: K,
    fn: (e: DocumentEventMap[K]) => void,
    capture = false,
  ) => {
    target.addEventListener(type, fn, capture);
    cleanups.push(() => {
      target.removeEventListener(type, fn, capture);
    });
  };
  root.addEventListener("focusin", (e) => {
    const cell = closestIn(e.target, ".cell");
    const b = cell && blockOf(cell);
    if (cell && b)
      cellFocus = { id: b.id, r: Number(cell.dataset["r"]), c: Number(cell.dataset["c"]) };
  });
  root.addEventListener("beforeinput", onBeforeInput);
  root.addEventListener("input", onInput);
  root.addEventListener("keydown", onKeyDown);
  root.addEventListener("click", onClick);
  root.addEventListener("mousedown", onMouseDownRoot);
  root.addEventListener("dblclick", onDblClick);
  root.addEventListener("pointerdown", onPointerDown);
  root.addEventListener("paste", onPaste);
  root.addEventListener("dragover", (e) => {
    e.preventDefault();
  });
  root.addEventListener("drop", onDrop);
  root.addEventListener("dragstart", (e) => {
    e.preventDefault();
  });
  root.addEventListener("blur", () => {
    root.querySelectorAll(".blk.cur").forEach((x) => {
      x.classList.remove("cur");
    });
  });
  host.addEventListener("mousemove", onHoverMove);
  host.addEventListener("mouseleave", onHoverLeave);
  cleanups.push(() => {
    host.removeEventListener("mousemove", onHoverMove);
    host.removeEventListener("mouseleave", onHoverLeave);
    cancelAnimationFrame(hoverFrame);
  });
  listen(document, "copy", (e) => {
    onCopy(e, false);
  });
  listen(document, "cut", (e) => {
    onCopy(e, true);
  });
  // A burst of selection changes is handled once, on the next frame.
  let selectionFrame = 0;
  listen(document, "selectionchange", () => {
    if (selectionFrame) return;
    selectionFrame = requestAnimationFrame(() => {
      selectionFrame = 0;
      normalizeCaret();
      markCur();
      if (fmt?.dataset["mode"] !== "link") showFmt();
    });
  });
  cleanups.push(() => {
    cancelAnimationFrame(selectionFrame);
    window.clearTimeout(repaintTimer);
  });
  listen(
    document,
    "mousedown",
    (e) => {
      const t = e.target;
      if (menu && !(t instanceof Node && menu.contains(t)) && !closestIn(t, ".bh")) closePops();
      if (fmt?.dataset["mode"] === "link" && !(t instanceof Node && fmt.contains(t)))
        hideFmtForce();
      if (
        selected.size &&
        !(t instanceof Node && (root.contains(t) || host.contains(t))) &&
        !(t instanceof Node && menu?.contains(t))
      ) {
        selected.clear();
        selClasses();
      }
    },
    true,
  );
  const onScroll = () => {
    if (slash || (menu && !menu.classList.contains("imgpick"))) closePops();
    if (fmt && fmt.style.display !== "none" && fmt.dataset["mode"] !== "link") showFmt();
  };
  const scroller = options.scrollArea ?? window;
  scroller.addEventListener("scroll", onScroll, { passive: true });
  cleanups.push(() => {
    scroller.removeEventListener("scroll", onScroll);
  });

  render();

  const load = (next: string) => {
    // A loaded doc replaces any edit still waiting to be reported; it isn't an edit itself.
    window.clearTimeout(changeTimer);
    changeTimer = undefined;
    generation += 1;
    writing = false;
    root.contentEditable = "true";
    blocks = fromMarkdown(next);
    hist = [];
    fut = [];
    selected.clear();
    render();
  };

  return {
    load,
    update: async (next: string, animate: boolean) => {
      const before = blocks.map((b) => toMarkdown([b]));
      load(next);
      if (!animate || reducedMotion()) return;
      const ids = changedBlocks(
        before,
        blocks.map((b) => toMarkdown([b])),
      ).flatMap((i) => {
        const b = at(i);
        return b ? [b.id] : [];
      });
      await typeIn(ids);
    },
    mark(sections: readonly (string | null)[]) {
      marked = sections;
      remark();
      blocks.forEach((b) => {
        blkEl(b.id)?.classList.toggle("ai-mark", markedIds.has(b.id));
      });
      const inside = nestedMarks();
      nested.forEach((inner) => {
        inner.mark(inside);
      });
    },
    sectionElements(section: string | null): HTMLElement[] | null {
      const found = sectionBlocks(blocks, [section]);
      if (found.size > 0)
        return blocks.flatMap((b, i) => {
          const el = found.has(i) ? blkEl(b.id) : null;
          return el ? [el] : [];
        });
      // A collapsible section's contents are drawn by its own editor, and only while it's open.
      for (const b of blocks) {
        if (b.type !== "toggle") continue;
        const inner = nested.get(b.id);
        const els = inner
          ? inner.sectionElements(section)
          : sectionBlocks(parse(b.body), [section]).size > 0
            ? []
            : null;
        if (els !== null) return els;
      }
      return null;
    },
    replace: async (next: string, animate: boolean) => {
      closePops();
      hideFmtForce();
      edit(
        () => {
          blocks = parse(next);
          selected.clear();
          return "none";
        },
        undefined,
        false,
      );
      if (!animate || reducedMotion()) return;
      await writeIn();
    },
    append: async (next: string, animate: boolean) => {
      closePops();
      hideFmtForce();
      const kept = isBlank(blocks) ? [] : blocks;
      edit(() => {
        blocks = [...kept, ...parse(next)];
        selected.clear();
        return "none";
      });
      if (!animate || reducedMotion()) return;
      await writeIn(kept.length);
    },
    hasFocus: () => document.activeElement === root || selected.size > 0,
    focusStart() {
      selected.clear();
      selClasses();
      const b = blocks.find((x) => TEXT_TYPES.has(x.type) && !isHeading(x)) ?? blocks[0];
      if (b) setCaret(ceOf(b.id), 0);
    },
    markdown: currentMarkdown,
    flush: flushChanges,
    fileDragOver: (y: number) => {
      showDrop(gapAt(y));
    },
    fileDragLeave: hideDrop,
    fileDrop: (y: number) => {
      hideDrop();
      // Remember the block they go before, so edits while they upload don't move them.
      const before = blocks[gapAt(y).i]?.id ?? null;
      return (srcs: readonly string[]) => {
        if (srcs.length === 0) return;
        closePops();
        hideFmtForce();
        edit(() => {
          const added = srcs.map((src) => makeBlock("image", "", { src }));
          if (isBlank(blocks)) blocks = added;
          else {
            const at = before === null ? -1 : idx(before);
            blocks.splice(at < 0 ? blocks.length : at, 0, ...added);
          }
          selected = new Set(added.map((b) => b.id));
          return "none";
        });
      };
    },
    destroy() {
      window.clearTimeout(changeTimer);
      unmountNested();
      cleanups.forEach((fn) => {
        fn();
      });
      closePops();
      fmt?.remove();
      hideDrop();
      root.remove();
      handle.remove();
    },
  };
}
