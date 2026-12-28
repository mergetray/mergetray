import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const stylesPath = resolve(import.meta.dirname, "styles.css");
const stylesCss = readFileSync(stylesPath, "utf8");

function stripComments(css: string): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, "");
}

function normalizeHex(raw: string): string | null {
  const value = raw.trim();
  if (/^#[0-9a-fA-F]{6}$/.test(value)) return value.toLowerCase();
  if (/^#[0-9a-fA-F]{3}$/.test(value)) {
    const r = value[1] ?? "0";
    const g = value[2] ?? "0";
    const b = value[3] ?? "0";
    return `#${r}${r}${g}${g}${b}${b}`.toLowerCase();
  }
  return null;
}

function relativeLuminance(hex: string): number {
  const value = Number.parseInt(hex.slice(1), 16);
  const channels = [(value >> 16) & 255, (value >> 8) & 255, value & 255].map((channel) => {
    const normalized = channel / 255;
    return normalized <= 0.03928 ? normalized / 12.92 : ((normalized + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * (channels[0] ?? 0) + 0.7152 * (channels[1] ?? 0) + 0.0722 * (channels[2] ?? 0);
}

function contrastRatio(foreground: string, background: string): number {
  const a = relativeLuminance(foreground);
  const b = relativeLuminance(background);
  const lighter = Math.max(a, b);
  const darker = Math.min(a, b);
  return (lighter + 0.05) / (darker + 0.05);
}

/** Collect all custom property declarations across every matching selector block in source order. */
function extractThemeTokens(css: string, selector: RegExp): Record<string, string> {
  const clean = stripComments(css);
  const flags = selector.flags.includes("g") ? selector.flags : `${selector.flags}g`;
  const globalSelector = new RegExp(selector.source, flags);
  const tokens: Record<string, string> = {};
  for (const match of clean.matchAll(globalSelector)) {
    const body = match[1];
    if (!body) continue;
    for (const token of body.matchAll(/--([a-z0-9-]+)\s*:\s*([^;]+);/g)) {
      const name = token[1];
      const value = token[2]?.trim();
      if (name && value) tokens[name] = value;
    }
  }
  return tokens;
}

/** Resolve `var(--other)` chains and 3-digit hex tokens into `#rrggbb`, throwing on unsupported formats. */
function resolveColorToken(
  tokens: Record<string, string>,
  name: string,
  seen = new Set<string>(),
): string {
  if (seen.has(name)) throw new Error(`Circular CSS token reference involving --${name}`);
  const raw = tokens[name];
  if (raw === undefined) throw new Error(`Missing CSS token --${name}`);
  const hex = normalizeHex(raw);
  if (hex !== null) return hex;
  const varMatch = /^var\(\s*--([a-z0-9-]+)\s*\)$/.exec(raw);
  if (varMatch?.[1]) {
    seen.add(name);
    return resolveColorToken(tokens, varMatch[1], seen);
  }
  throw new Error(`Unsupported color value for --${name}: "${raw}"`);
}

function splitTopLevelCommas(selector: string): string[] {
  const parts: string[] = [];
  let parenDepth = 0;
  let bracketDepth = 0;
  let quote: string | null = null;
  let start = 0;

  for (let i = 0; i < selector.length; i++) {
    const ch = selector[i];
    if (quote !== null) {
      if (ch === "\\" && i + 1 < selector.length) {
        i++;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === "(") parenDepth++;
    else if (ch === ")") parenDepth = Math.max(0, parenDepth - 1);
    else if (ch === "[") bracketDepth++;
    else if (ch === "]") bracketDepth = Math.max(0, bracketDepth - 1);
    else if (ch === "," && parenDepth === 0 && bracketDepth === 0) {
      parts.push(selector.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(selector.slice(start).trim());
  return parts;
}

type BlockKind = "layer" | "keyframes" | "conditional" | "rule";

/**
 * Returns unlayered selectors (including inside `@media` / `@supports` / `@container`)
 * that target bare HTML elements or `*` / `:focus-visible`. Unlayered element resets
 * override Tailwind's `@layer utilities` and break utility classes on primitives.
 */
function findUnlayeredBareElementResets(css: string): string[] {
  const clean = stripComments(css);
  const bareElement = /^(?:\*|html|body|input|textarea|select|button|p|h[1-6]|:focus-visible)$/;
  const violations: string[] = [];

  const stack: BlockKind[] = [];
  let selectorStart = 0;
  let quote: string | null = null;

  const insideLayer = () => stack.includes("layer");
  const insideKeyframes = () => stack.includes("keyframes");
  const insideRule = () => stack.includes("rule");

  for (let i = 0; i < clean.length; i++) {
    const ch = clean[i];
    if (quote !== null) {
      if (ch === "\\" && i + 1 < clean.length) {
        i++;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === "{") {
      const header = clean.slice(selectorStart, i).trim();
      let kind: BlockKind;
      if (/^@layer\b/i.test(header)) {
        kind = "layer";
      } else if (/^@(?:-[a-z]+-)?keyframes\b/i.test(header)) {
        kind = "keyframes";
      } else if (header.startsWith("@")) {
        kind = "conditional";
      } else {
        kind = "rule";
        if (!insideLayer() && !insideKeyframes() && !insideRule()) {
          for (const part of splitTopLevelCommas(header)) {
            if (bareElement.test(part)) violations.push(part);
          }
        }
      }
      stack.push(kind);
      selectorStart = i + 1;
    } else if (ch === "}") {
      stack.pop();
      selectorStart = i + 1;
    } else if (ch === ";" && !insideRule()) {
      selectorStart = i + 1;
    }
  }

  return violations;
}

describe("styles.css design-system invariants", () => {
  const light = extractThemeTokens(stylesCss, /:root\s*\{([\s\S]*?)\}/g);
  const darkOverrides = extractThemeTokens(
    stylesCss,
    /:root\[data-theme="dark"\]\s*\{([\s\S]*?)\}/g,
  );
  const redGreenOverrides = extractThemeTokens(
    stylesCss,
    /:root\[data-vision="red_green"\]\s*\{([\s\S]*?)\}/g,
  );
  const darkRedGreenOverrides = extractThemeTokens(
    stylesCss,
    /:root\[data-theme="dark"\]\[data-vision="red_green"\]\s*\{([\s\S]*?)\}/g,
  );
  const dark = { ...light, ...darkOverrides };
  const lightRedGreen = { ...light, ...redGreenOverrides };
  const darkRedGreen = { ...dark, ...redGreenOverrides, ...darkRedGreenOverrides };

  const pairs: readonly [string, string, string][] = [
    ["text on surface", "text", "surface"],
    ["text on bg", "text", "bg"],
    ["text-muted on surface", "text-muted", "surface"],
    ["text-muted on bg", "text-muted", "bg"],
    ["text-faint on surface", "text-faint", "surface"],
    ["text-faint on bg", "text-faint", "bg"],
    ["text-faint on surface-muted", "text-faint", "surface-muted"],
    ["primary-text on primary", "primary-text", "primary"],
    ["accent on surface", "accent", "surface"],
    ["link on surface", "link", "surface"],
    ["needs-you on surface", "needs-you", "surface"],
    ["needs-you on needs-you-bg", "needs-you", "needs-you-bg"],
    ["done on surface", "done", "surface"],
    ["done on done-bg", "done", "done-bg"],
    ["danger on surface", "danger", "surface"],
    ["danger on danger-bg", "danger", "danger-bg"],
    ["active on surface", "active", "surface"],
    ["active on active-bg", "active", "active-bg"],
    ["snoozed on snoozed-bg", "snoozed", "snoozed-bg"],
    ["merged on merged-bg", "merged", "merged-bg"],
  ];

  for (const [themeName, tokens] of [
    ["light", light],
    ["dark", dark],
    ["light (red-green safe)", lightRedGreen],
    ["dark (red-green safe)", darkRedGreen],
  ] as const) {
    it(`meets WCAG AA (>= 4.5:1) for semantic token pairs in ${themeName}`, () => {
      const failures: string[] = [];
      for (const [label, fgName, bgName] of pairs) {
        const fg = resolveColorToken(tokens, fgName);
        const bg = resolveColorToken(tokens, bgName);
        const ratio = contrastRatio(fg, bg);
        if (ratio < 4.5) {
          failures.push(`${label}: ${fg} on ${bg} = ${ratio.toFixed(2)}:1`);
        }
      }
      expect(failures).toEqual([]);
    });
  }

  // Chart series fills (Plasma stops and "Other") are graphics, so they need
  // 3:1 against the card (WCAG 1.4.11), and a checked legend box's check
  // needs 3:1 against each fill.
  const chartFills = ["plasma-1", "plasma-2", "plasma-3", "plasma-4", "plasma-5", "series-other"];
  for (const [themeName, tokens] of [
    ["light", light],
    ["dark", dark],
  ] as const) {
    it(`keeps chart series fills and checks at >= 3:1 in ${themeName}`, () => {
      const surface = resolveColorToken(tokens, "surface");
      const check = resolveColorToken(tokens, "series-check");
      const failures: string[] = [];
      for (const name of chartFills) {
        const fill = resolveColorToken(tokens, name);
        const onCard = contrastRatio(fill, surface);
        const checkOnFill = contrastRatio(check, fill);
        if (onCard < 3) failures.push(`--${name} on surface = ${onCard.toFixed(2)}:1`);
        if (checkOnFill < 3) failures.push(`check on --${name} = ${checkOnFill.toFixed(2)}:1`);
      }
      expect(failures).toEqual([]);
    });
  }

  it("merges multiple theme blocks, expands 3-digit hex, resolves var() aliases, and rejects unsupported formats", () => {
    const sample = `
      :root { --surface: #fff; --text: #111; }
      :root { --alias: var(--text); --bad: rgb(10 20 30); }
    `;
    const tokens = extractThemeTokens(sample, /:root\s*\{([\s\S]*?)\}/g);
    expect(resolveColorToken(tokens, "surface")).toBe("#ffffff");
    expect(resolveColorToken(tokens, "alias")).toBe("#111111");
    expect(() => resolveColorToken(tokens, "bad")).toThrow(/Unsupported color value/);
  });

  it("keeps bare element resets inside @layer base (including inside @media / @supports)", () => {
    expect(findUnlayeredBareElementResets(stylesCss)).toEqual([]);
    expect(findUnlayeredBareElementResets("button { color: inherit; }")).toEqual(["button"]);
    expect(
      findUnlayeredBareElementResets("@media (hover: hover) { button { color: inherit; } }"),
    ).toEqual(["button"]);
    expect(
      findUnlayeredBareElementResets("@supports (color: oklch(0 0 0)) { p { margin: 0; } }"),
    ).toEqual(["p"]);
    expect(
      findUnlayeredBareElementResets(
        "@layer base { @media (hover: hover) { button { color: inherit; } } }",
      ),
    ).toEqual([]);
    expect(findUnlayeredBareElementResets("@keyframes pulse { from { opacity: 0; } }")).toEqual([]);
  });
});

describe("the Design tab's page frame before its page paints", () => {
  const css = stripComments(stylesCss);
  const rule = (selector: string) =>
    new RegExp(`(^|\\n)${selector.replace(/[.[\]():]/g, "\\$&")}\\s*\\{([^}]*)\\}`).exec(
      css,
    )?.[2] ?? "";

  // White under a loaded page without a background of its own, as in a browser.
  it("is white under a loaded page", () => {
    expect(rule(".design-frame")).toMatch(/background: white/);
  });

  // The app's surface until it loads, so dark mode doesn't flash white, and a
  // light frame document, so an empty one is see-through rather than opaque white.
  it("is the app's surface until the page loads, and see-through while empty", () => {
    expect(rule(".design-frame:not([data-loaded])")).toMatch(/background: var\(--surface\)/);
    expect(rule(".design-frame")).toMatch(/color-scheme: light/);
  });
});
