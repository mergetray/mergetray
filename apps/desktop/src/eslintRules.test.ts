import { ESLint } from "eslint";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const desktopDir = resolve(import.meta.dirname, "..");
const eslint = new ESLint({
  cwd: desktopDir,
  overrideConfigFile: resolve(desktopDir, "eslint.config.js"),
});

async function ruleIds(code: string, relativePath = "src/App.tsx"): Promise<string[]> {
  const results = await eslint.lintText(code, { filePath: resolve(desktopDir, relativePath) });
  return results.flatMap((result) =>
    result.messages
      .map((message) => message.ruleId)
      .filter((id): id is string => id?.startsWith("mergetray/") === true),
  );
}

describe("eslint.config.js mergetray design-system rules", () => {
  it("flags Tailwind `!` modifiers (including variants, arbitrary variants, and v3 leading `!`) without false-positiving on UI prose", async () => {
    const prose = `
      export const messages = [
        "Nothing left!",
        "That is right!",
        "Out of order!",
        "No items!",
        "All hidden!",
        "tip:done!",
      ];
    `;
    expect(await ruleIds(prose)).toEqual([]);

    const badTokens = [
      `export const a = "hover:!text-[var(--text)]";`,
      `export const b = "focus-visible:!outline-none";`,
      `export const c = "data-checked:!bg-[var(--primary)]";`,
      `export const d = "[&_svg]:size-4!";`,
      `export const e = "font-medium!";`,
      `export function F() { return <div className="hidden!" />; }`,
    ];
    for (const sample of badTokens) {
      expect(await ruleIds(sample), sample).toContain("mergetray/no-tailwind-important");
    }
  }, 30_000);

  it("flags raw colors in module-level class maps, directional borders, shadows, and inline styles", async () => {
    const badColors = [
      `export const variants = { bad: "bg-[#123456]" };`,
      `export const merged = { bad: "text-[light-dark(#8250df,#a371f7)]" };`,
      `export const dir = "border-t-[#e4e4e0]";`,
      `export const ring = "ring-offset-[#ffffff]";`,
      `export const sh = "shadow-[0_1px_2px_rgb(0_0_0/0.2)]";`,
      `export function S() { return <div style={{ borderTopColor: "#fff" }} />; }`,
    ];
    for (const sample of badColors) {
      expect(await ruleIds(sample), sample).toContain("mergetray/no-raw-color");
    }

    const valid = `
      export const variants = { ok: "bg-[var(--surface)] border-t-[var(--border)] shadow-[var(--shadow)]" };
      export const placeholder = "owner/repo#123";
      export function S() { return <div style={{ borderTopColor: "var(--border)" }} />; }
    `;
    expect(await ruleIds(valid)).toEqual([]);
  }, 30_000);

  it("blocks direct @headlessui/react Button imports outside Button.tsx and IconButton.tsx", async () => {
    const sample = `import { Button } from "@headlessui/react"; export const x = Button;`;
    expect(await ruleIds(sample, "src/App.tsx")).toContain("mergetray/no-headless-button");
    expect(await ruleIds(sample, "src/components/Button.tsx")).not.toContain(
      "mergetray/no-headless-button",
    );
  }, 30_000);
});
