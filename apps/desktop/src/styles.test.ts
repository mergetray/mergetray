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

  // The sidebar selection (selected nav page, the stream you're viewing, and
  // picked streams) and keyboard focus on sidebar rows are shown by the row's
  // background alone. Text on every one of those fills keeps 4.5:1 (WCAG 1.4.3).
  const selectionFills = ["selected-bg", "selected-hover-bg", "selected-focus-bg"];
  const rowFills = [...selectionFills, "focus-bg"];

  // Rows that are selected, picked or focused swap faint text for the muted
  // tone (see "Faint text in a selected or focused row" in styles.css).
  const rowFocus =
    ":has(> .tree-label:focus-visible, > .tree-chevron:focus-visible, > .tree-more > .tree-more-button:focus-visible)";
  const normalizeSelector = (selector: string) =>
    selector.replace(/\s+/g, " ").replace(/\( /g, "(").replace(/ \)/g, ")");
  const faintOverrideSelectors = new Set<string>();
  for (const rule of stripComments(stylesCss).matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/--text-faint\s*:\s*var\(--text-muted\)/.test(rule[2] ?? "")) continue;
    for (const selector of splitTopLevelCommas(rule[1] ?? "")) {
      faintOverrideSelectors.add(normalizeSelector(selector));
    }
  }
  const faintOverriddenOn = {
    "selected-bg": [".nav-item-selected", ".tree-row-selected", ".tree-row-picked"],
    "selected-hover-bg": [".nav-item-selected", ".tree-row-selected", ".tree-row-picked"],
    "selected-focus-bg": [".nav-item-selected", ".tree-row-selected", ".tree-row-picked"],
    "focus-bg": [".nav-item:focus-visible", `.tree-row${rowFocus}`],
  } as const;

  it("swaps faint text for the muted tone on every selected or focused row", () => {
    for (const selectors of Object.values(faintOverriddenOn)) {
      for (const selector of selectors) expect(faintOverrideSelectors).toContain(selector);
    }
  });

  // Focus on the title, chevron or ⋯ button fills the whole row.
  it("fills the whole row while its title, chevron or ⋯ button has focus", () => {
    const rowFocusRules = new Map<string, string>();
    for (const rule of stripComments(stylesCss).matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      for (const selector of splitTopLevelCommas(rule[1] ?? "")) {
        const normalized = normalizeSelector(selector);
        const background = /(?:^|;)\s*background\s*:\s*([^;]+)/.exec(rule[2] ?? "")?.[1]?.trim();
        if (background) rowFocusRules.set(normalized, background);
      }
    }
    expect(rowFocusRules.get(`.tree-row${rowFocus}`)).toBe("var(--focus-bg)");
    expect(rowFocusRules.get(`.tree-row-selected${rowFocus}`)).toBe("var(--selected-focus-bg)");
    expect(rowFocusRules.get(`.tree-row-picked${rowFocus}`)).toBe("var(--selected-focus-bg)");
  });

  // An offline row fades, but a selected, picked or focused one fades only its
  // contents so its fill stays at full strength.
  it("keeps the fill of a selected, picked or focused offline row at full strength", () => {
    const opacityBySelector = new Map<string, string>();
    for (const rule of stripComments(stylesCss).matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const opacity = /(?:^|;)\s*opacity\s*:\s*([^;]+)/.exec(rule[2] ?? "")?.[1]?.trim();
      if (!opacity) continue;
      for (const selector of splitTopLevelCommas(rule[1] ?? "")) {
        opacityBySelector.set(normalizeSelector(selector), opacity);
      }
    }
    for (const row of [
      ".tree-row-offline:is(.tree-row-selected, .tree-row-picked)",
      `.tree-row-offline${rowFocus}`,
    ]) {
      expect(opacityBySelector.get(row)).toBe("1");
      expect(opacityBySelector.get(`${row} > :not(.tree-chevron, .tree-more)`)).toBe("0.55");
    }
  });

  for (const [themeName, tokens] of [
    ["light", light],
    ["dark", dark],
    ["light (red-green safe)", lightRedGreen],
    ["dark (red-green safe)", darkRedGreen],
  ] as const) {
    it(`keeps text readable on sidebar selection and focus fills in ${themeName}`, () => {
      const failures: string[] = [];
      for (const name of rowFills) {
        const fill = resolveColorToken(tokens, name);
        for (const text of ["text", "text-muted", "text-faint"]) {
          // Faint text on these fills is drawn in the muted tone (checked above).
          const drawnAs = text === "text-faint" && name in faintOverriddenOn ? "text-muted" : text;
          const ratio = contrastRatio(resolveColorToken(tokens, drawnAs), fill);
          if (ratio < 4.5) failures.push(`${text} on --${name} = ${ratio.toFixed(2)}:1`);
        }
      }
      expect(failures).toEqual([]);
    });

    // The focused ⋯ button sits on the row's focus fill and has to stand
    // apart from it.
    it(`sets the focused ⋯ button apart from the row's focus fill in ${themeName}`, () => {
      const button = resolveColorToken(tokens, "surface-hover");
      for (const row of ["focus-bg", "selected-focus-bg"]) {
        expect(contrastRatio(button, resolveColorToken(tokens, row))).toBeGreaterThanOrEqual(1.15);
      }
    });

    it(`tints the sidebar selection blue and sets focus apart from it in ${themeName}`, () => {
      const failures: string[] = [];
      for (const name of selectionFills) {
        const value = Number.parseInt(resolveColorToken(tokens, name).slice(1), 16);
        const red = (value >> 16) & 255;
        const blue = value & 255;
        if (blue - red < 24) failures.push(`--${name} isn't blue`);
      }
      const distinct = new Set(rowFills.map((name) => resolveColorToken(tokens, name)));
      if (distinct.size !== rowFills.length) failures.push("row fills repeat a color");
      expect(failures).toEqual([]);
    });
  }

  // Selection and focus on sidebar rows draw no lines: no bar, border, outline
  // or ring, only the background.
  it("shows sidebar selection and focus through the background only", () => {
    const sidebarRow =
      /\.(?:nav-item|tree-row|tree-label|tree-chevron|tree-more-button)(?:-selected|-picked|-joined-up|-joined-down)?\b/;
    const decoration =
      /(?:^|;)\s*(?:border(?:-(?:left|right|top|bottom))?(?:-(?:width|style|color))?|box-shadow|outline(?:-(?:width|style|color))?)\s*:\s*([^;]+)/g;
    const failures: string[] = [];
    for (const rule of stripComments(stylesCss).matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const body = rule[2] ?? "";
      for (const selector of splitTopLevelCommas(rule[1] ?? "")) {
        if (!sidebarRow.test(selector)) continue;
        const stateful = /selected|picked|joined|:focus|:hover/.test(selector);
        if (!stateful) continue;
        if (/::?(?:before|after)\b/.test(selector))
          failures.push(`${selector} draws a pseudo-element`);
        for (const declaration of body.matchAll(decoration)) {
          const value = declaration[1]?.trim();
          if (value !== "none" && value !== "0")
            failures.push(`${selector}: ${declaration[0].trim()}`);
        }
      }
    }
    expect(failures).toEqual([]);
    const withoutOutline = new Set<string>();
    for (const rule of stripComments(stylesCss).matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!/outline:\s*none/.test(rule[2] ?? "")) continue;
      for (const selector of splitTopLevelCommas(rule[1] ?? "")) withoutOutline.add(selector);
    }
    for (const selector of [
      ".nav-item:focus-visible",
      ".tree-label:focus-visible",
      ".tree-chevron:focus-visible",
      ".tree-more-button:focus-visible",
    ]) {
      expect(withoutOutline).toContain(selector);
    }
  });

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
    expect(rule(".design-frame:not([data-loaded])")).toMatch(/color-scheme: light/);
  });

  // Once loaded, the page prefers the app's scheme, so a dark page isn't shown light.
  it("leaves a loaded page the app's scheme", () => {
    expect(rule(".design-frame")).not.toMatch(/color-scheme/);
    const schemed = [
      ...css.matchAll(/(^|\n)([^{}\n]*\.design-frame[^{}\n]*)\{[^}]*color-scheme/g),
    ].map((match) => match[2]?.trim());
    expect(schemed).toEqual([".design-frame:not([data-loaded])"]);
  });
});

describe("the Design tab's panel", () => {
  const css = stripComments(stylesCss);
  const rule = (selector: string) =>
    new RegExp(`(^|\\n)${selector.replace(/[.[\]():]/g, "\\$&")}\\s*\\{([^}]*)\\}`).exec(
      css,
    )?.[2] ?? "";

  // The canvas fills it, side to side, and a notice taller than the panel
  // (a preview to tear down) scrolls, so its buttons can be reached.
  it("scrolls up and down, never sideways", () => {
    const panel = rule(".stream-tab-scroll:has(> .design-tab)");
    expect(panel).toMatch(/overflow-x: hidden/);
    expect(panel).toMatch(/overflow-y: auto/);
    expect(panel).not.toMatch(/overflow: hidden/);
  });
});
