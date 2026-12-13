/**
 * Syntax highlighting for the context doc's code blocks, with the
 * highlight.js build the app already ships for transcripts.
 */
import hljs from "highlight.js/lib/common";

import { escapeHtml } from "./contextDoc";

/** The editor's language names, as highlight.js knows them. */
const GRAMMAR: Record<string, string> = {
  TypeScript: "typescript",
  JavaScript: "javascript",
  Rust: "rust",
  Shell: "bash",
  JSON: "json",
  SQL: "sql",
  Diff: "diff",
  HTML: "xml",
  CSS: "css",
  Python: "python",
  Go: "go",
  YAML: "yaml",
  Markdown: "markdown",
};
const NAME_OF: Record<string, string> = Object.fromEntries(
  Object.entries(GRAMMAR).map(([name, grammar]) => [grammar, name]),
);
const DETECTABLE = Object.values(GRAMMAR);
/** Below this, a guess is noise: show the text plain. */
const MIN_RELEVANCE = 3;
const HAS_TAGS = /<([a-z][\w-]*)(\s[^>]*)?>[\s\S]*?<\/\1>|<[a-z][\w-]*(\s[^>]*)?\/>/i;
/** Recent results, so redrawing a doc doesn't highlight its unchanged blocks again. */
const CACHE_SIZE = 64;
const cache = new Map<string, Highlighted>();

interface Highlighted {
  html: string;
  detected: string | null;
}

/**
 * Highlighted HTML for a block's text (escaped, with only highlight.js's
 * token spans), and the language "Auto" detected, if any.
 */
export function highlightCode(text: string, language: string): Highlighted {
  const key = `${language}\u0000${text}`;
  const hit = cache.get(key);
  if (hit !== undefined) {
    // Most recently used goes last; the oldest goes first when the cache is full.
    cache.delete(key);
    cache.set(key, hit);
    return hit;
  }
  const result = highlightUncached(text, language);
  cache.set(key, result);
  if (cache.size > CACHE_SIZE) {
    const oldest = cache.keys().next();
    if (oldest.done !== true) cache.delete(oldest.value);
  }
  return result;
}

function highlightUncached(text: string, language: string): Highlighted {
  if (text.trim() === "") return { html: escapeHtml(text), detected: null };
  const grammar = GRAMMAR[language];
  if (grammar !== undefined)
    return {
      html: hljs.highlight(text, { language: grammar, ignoreIllegals: true }).value,
      detected: null,
    };
  if (language !== "Auto") return { html: escapeHtml(text), detected: null };
  let guess = hljs.highlightAuto(text, DETECTABLE);
  // Tag names read as CSS selectors too; real tags mean markup.
  if ((guess.language === "css" || guess.language === undefined) && HAS_TAGS.test(text))
    guess = {
      ...hljs.highlight(text, { language: "xml", ignoreIllegals: true }),
      relevance: MIN_RELEVANCE,
    };
  const detected = guess.language === undefined ? undefined : NAME_OF[guess.language];
  if (detected === undefined || guess.relevance < MIN_RELEVANCE)
    return { html: escapeHtml(text), detected: null };
  return { html: guess.value, detected };
}
