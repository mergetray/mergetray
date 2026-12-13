/**
 * Remembers how stream tools are docked, on this device. Every stream shares
 * one layout, so switching streams never changes the arrangement. A default,
 * kept apart, is what Reset layout returns to. A convenience only: it silently
 * starts fresh if storage is unavailable or damaged.
 */
import { forgetStored, readStored, writeStored } from "./storage";

export const TOOL_LAYOUT_KEY = "mergetray.toolLayouts.shared.v1";
const DEFAULT_TOOL_LAYOUT_KEY = "mergetray.toolLayouts.default.v1";
/** Layouts were once kept per stream, most recently saved last. */
export const LEGACY_TOOL_LAYOUTS_KEY = "mergetray.toolLayouts.v1";

/** Layouts from the former Workflows tab are stored under the old key. */
export type ToolSet = "workflow" | "workflows";
type Layouts = Partial<Record<ToolSet, unknown>>;

function parseLayouts(raw: string | null): Layouts | null {
  try {
    const parsed: unknown = raw === null ? null : JSON.parse(raw);
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

/** The most recently arranged stream's layouts, from when each stream had its own. */
function legacyLayouts(): Layouts {
  try {
    const raw = readStored(LEGACY_TOOL_LAYOUTS_KEY);
    const parsed: unknown = raw === null ? null : JSON.parse(raw);
    if (!Array.isArray(parsed)) return {};
    const layouts: Layouts = {};
    for (const entry of parsed) {
      if (!Array.isArray(entry)) continue;
      const value: unknown = entry[1];
      if (typeof value !== "object" || value === null) continue;
      // Later entries were saved more recently.
      if ("workflow" in value) layouts.workflow = value.workflow;
      if ("workflows" in value) layouts.workflows = value.workflows;
    }
    return layouts;
  } catch {
    return {};
  }
}

function load(): Layouts {
  return parseLayouts(readStored(TOOL_LAYOUT_KEY)) ?? legacyLayouts();
}

function store(layouts: Layouts) {
  writeStored(TOOL_LAYOUT_KEY, JSON.stringify(layouts));
  forgetStored(LEGACY_TOOL_LAYOUTS_KEY);
}

/** The layout every stream opens in, if you've arranged one. */
export function rememberedToolLayout(tools: ToolSet): unknown {
  return load()[tools] ?? null;
}

export function rememberToolLayout(tools: ToolSet, layout: unknown): void {
  store({ ...load(), [tools]: layout });
}

/** Forgets the arranged layout, so every stream follows the default again. */
export function forgetToolLayout(tools: ToolSet): void {
  const layouts = load();
  if (layouts[tools] === undefined) return;
  store(Object.fromEntries(Object.entries(layouts).filter(([key]) => key !== tools)));
}

function loadDefaults(): Layouts {
  return parseLayouts(readStored(DEFAULT_TOOL_LAYOUT_KEY)) ?? {};
}

/** What Reset layout returns to, if you saved one. */
export function defaultToolLayout(tools: ToolSet): unknown {
  return loadDefaults()[tools] ?? null;
}

export function rememberDefaultToolLayout(tools: ToolSet, layout: unknown): void {
  writeStored(DEFAULT_TOOL_LAYOUT_KEY, JSON.stringify({ ...loadDefaults(), [tools]: layout }));
}
