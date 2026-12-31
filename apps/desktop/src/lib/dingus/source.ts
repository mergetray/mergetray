/**
 * Reads a skin's module for what breaks the contract, before it starts. The core
 * runs the same check when a skin is saved or imported
 * (`crates/core/src/dingus_skins/source.rs`); both are held to
 * `source_cases.json`, so keep them in step.
 *
 * It reads tokens, not words: comments, strings, and template text are skipped,
 * so "// require a soft shadow" is fine. A regular expression is skipped too,
 * unless it holds `import(`, since without a parser a `/` can't always be told
 * from division. It's a check for mistakes, not a wall against code written to
 * get past it: the worker's content security policy and its removal of loading
 * globals are the real guard. This catches a module that wouldn't fit the
 * contract before it runs, with a clear reason.
 */

/** The largest module a skin can be. Matches the core. */
export const MAX_SOURCE_BYTES = 256 * 1024;

/** One way a module breaks the contract, by the name `source_cases.json` uses. */
export type SourceProblem =
  | "empty"
  | "too_large"
  | "no_default_export"
  /** An import declaration, `import()`, or `export … from`. */
  | "import"
  | "import_scripts"
  | "require";

const LOADS_NOTHING = "Skins get three.js from their context and load nothing.";

const MESSAGES: Record<SourceProblem, string> = {
  empty: "The module is empty.",
  too_large: `The module is larger than ${String(MAX_SOURCE_BYTES / 1024)} KB.`,
  no_default_export: "The module has no default export.",
  import: `The module imports something. ${LOADS_NOTHING}`,
  import_scripts: `The module calls \`importScripts\`. ${LOADS_NOTHING}`,
  require: `The module calls \`require\`. ${LOADS_NOTHING}`,
};

type Token =
  | { kind: "word"; word: string }
  | { kind: "punct"; char: string }
  /** A string or a template literal's text; what's in it doesn't matter. */
  | { kind: "text" }
  | { kind: "number" }
  /** A regular expression, and whether its body would read as `import(` were it code. */
  | { kind: "regex"; callsImport: boolean };

/** Words after which a `/` starts a regular expression rather than dividing. */
const BEFORE_REGEX = new Set([
  "return",
  "typeof",
  "instanceof",
  "in",
  "of",
  "new",
  "delete",
  "void",
  "throw",
  "case",
  "do",
  "else",
  "yield",
  "await",
]);

const isWordStart = (c: string) => /[\p{L}_$]/u.test(c);
const isWordChar = (c: string) => /[\p{L}\p{N}_$]/u.test(c);
const isDigit = (c: string) => c >= "0" && c <= "9";
const isWhitespace = (c: string) => /\s/u.test(c);

/**
 * Whether skipped text reads as `import(`. Telling a regular expression from
 * division takes a parser (`{} / import(…) / 1` divides), so a regular
 * expression that holds this counts as a load. The cost of a wrong guess is a retry.
 */
const callsImport = (text: string) => /(?:^|[^\p{L}\p{N}_$.])import\s*\(/u.test(text);

/** Whether a `/` after `previous` starts a regular expression. */
function regexAllowed(previous: Token | undefined): boolean {
  if (previous === undefined) return true;
  switch (previous.kind) {
    case "punct":
      return previous.char !== ")" && previous.char !== "]";
    case "word":
      return BEFORE_REGEX.has(previous.word);
    case "text":
    case "number":
    case "regex":
      return false;
  }
}

/** The module's tokens, without comments. */
function tokenize(source: string): Token[] {
  const chars = Array.from(source);
  const out: Token[] = [];
  // How deep in `{` each open template expression (`${`) is.
  const templates: number[] = [];
  const at = (index: number) => chars[index] ?? "";

  /** Past a string that opened with `quote`, from just inside it. */
  const skipString = (start: number, quote: string) => {
    let i = start;
    while (i < chars.length) {
      const c = at(i);
      i += 1;
      if (c === "\\") i += 1;
      else if (c === quote || c === "\n") break;
    }
    return i;
  };

  /** Past a template's text: to its closing backtick, or into a `${` expression. */
  const skipTemplate = (start: number) => {
    out.push({ kind: "text" });
    let i = start;
    while (i < chars.length) {
      const c = at(i);
      i += 1;
      if (c === "\\") i += 1;
      else if (c === "`") break;
      else if (c === "$" && at(i) === "{") {
        templates.push(0);
        out.push({ kind: "punct", char: "(" });
        return i + 1;
      }
    }
    return i;
  };

  /** Past a regular expression's closing `/` and flags, from just inside it. */
  const skipRegex = (start: number) => {
    let i = start;
    let inClass = false;
    while (i < chars.length) {
      const c = at(i);
      i += 1;
      if (c === "\\") i += 1;
      else if (c === "[") inClass = true;
      else if (c === "]") inClass = false;
      else if ((c === "/" && !inClass) || c === "\n") break;
    }
    while (i < chars.length && isWordChar(at(i))) i += 1;
    return i;
  };

  let i = 0;
  while (i < chars.length) {
    const c = at(i);
    const next = at(i + 1);
    if (isWhitespace(c)) {
      i += 1;
    } else if (c === "/" && next === "/") {
      while (i < chars.length && at(i) !== "\n") i += 1;
    } else if (c === "/" && next === "*") {
      i += 2;
      while (i < chars.length && !(at(i) === "*" && at(i + 1) === "/")) i += 1;
      i += 2;
    } else if (c === "'" || c === '"') {
      i = skipString(i + 1, c);
      out.push({ kind: "text" });
    } else if (c === "`") {
      i = skipTemplate(i + 1);
    } else if (c === "}" && templates.at(-1) === 0) {
      // The end of a template expression: back to its text.
      templates.pop();
      i = skipTemplate(i + 1);
    } else if (c === "/" && regexAllowed(out.at(-1))) {
      const start = i + 1;
      i = skipRegex(start);
      out.push({ kind: "regex", callsImport: callsImport(chars.slice(start, i).join("")) });
    } else if (isWordStart(c) || c === "#") {
      const start = i;
      i += 1;
      while (i < chars.length && isWordChar(at(i))) i += 1;
      out.push({ kind: "word", word: chars.slice(start, i).join("") });
    } else if (isDigit(c)) {
      while (i < chars.length && /[\w.]/u.test(at(i))) i += 1;
      out.push({ kind: "number" });
    } else {
      const depth = templates.at(-1);
      if (depth !== undefined) {
        if (c === "{") templates[templates.length - 1] = depth + 1;
        else if (c === "}") templates[templates.length - 1] = Math.max(0, depth - 1);
      }
      out.push({ kind: "punct", char: c });
      i += 1;
    }
  }
  return out;
}

/** What breaks the contract in `source`, in the order `source_cases.json` lists them. */
export function sourceFindings(source: string): SourceProblem[] {
  if (source.trim() === "") return ["empty"];
  const found: SourceProblem[] = [];
  if (new TextEncoder().encode(source).length > MAX_SOURCE_BYTES) found.push("too_large");
  const tokens = tokenize(source);
  const word = (index: number) => {
    const token = tokens[index];
    return token?.kind === "word" ? token.word : null;
  };
  const punct = (index: number) => {
    const token = tokens[index];
    return token?.kind === "punct" ? token.char : null;
  };
  let defaultExport = false;
  let imports = false;
  let importScripts = false;
  let requires = false;
  for (const [index, token] of tokens.entries()) {
    if (token.kind === "regex" && token.callsImport) imports = true;
    if (token.kind !== "word") continue;
    // `options.require` and `{ import: true }` name properties, not loads.
    const property = punct(index - 1) === ".";
    const next = tokens[index + 1];
    switch (token.word) {
      case "export":
        if (word(index + 1) === "default") defaultExport = true;
        break;
      case "import":
        if (
          !property &&
          (next?.kind === "word" ||
            next?.kind === "text" ||
            (next?.kind === "punct" && ["(", "{", "*"].includes(next.char)))
        ) {
          imports = true;
        }
        break;
      case "from":
        if (!property && next?.kind === "text") imports = true;
        break;
      case "importScripts":
        if (punct(index + 1) === "(") importScripts = true;
        break;
      case "require":
        if (!property && punct(index + 1) === "(") requires = true;
        break;
    }
  }
  if (!defaultExport) found.push("no_default_export");
  if (imports) found.push("import");
  if (importScripts) found.push("import_scripts");
  if (requires) found.push("require");
  return found;
}

/** What breaks the contract in `source`, in words. */
export function sourceProblems(source: string): string[] {
  return sourceFindings(source).map((problem) => MESSAGES[problem]);
}
