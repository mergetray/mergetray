import { describe, expect, it } from "vitest";
import { parseUnifiedDiff } from "./mockCode";

const DIFF = [
  "diff --git a/apps/website/homepage.js b/apps/website/homepage.js",
  "index 1111111..2222222 100644",
  "--- a/apps/website/homepage.js",
  "+++ b/apps/website/homepage.js",
  '@@ -45,2 +45,3 @@ const exploded = document.querySelector("#exploded");',
  " // Framed tightly.",
  "-const ROOM = { w: 4.6 };",
  "+const SCALE = 0.75;",
  "+const ROOM = { w: 4.6 / SCALE };",
  "diff --git a/apps/desktop/src/lib/websiteDemo.ts b/apps/desktop/src/lib/websiteDemo.ts",
  "new file mode 100644",
  "--- /dev/null",
  "+++ b/apps/desktop/src/lib/websiteDemo.ts",
  "@@ -0,0 +1 @@",
  "+export const WEBSITE_DEMO = true;",
  "\\ No newline at end of file",
  "",
].join("\n");

describe("parseUnifiedDiff", () => {
  it("reads each file's hunks, line numbers and counts from git diff", () => {
    const [changed, added] = parseUnifiedDiff(DIFF);
    expect(changed).toMatchObject({
      path: "apps/website/homepage.js",
      isNew: false,
      additions: 2,
      deletions: 1,
    });
    expect(changed?.hunks).toEqual([
      {
        header: '@@ -45,2 +45,3 @@ const exploded = document.querySelector("#exploded");',
        lines: [
          { kind: "context", oldLine: 45, newLine: 45, text: "// Framed tightly." },
          { kind: "deletion", oldLine: 46, newLine: null, text: "const ROOM = { w: 4.6 };" },
          { kind: "addition", oldLine: null, newLine: 46, text: "const SCALE = 0.75;" },
          {
            kind: "addition",
            oldLine: null,
            newLine: 47,
            text: "const ROOM = { w: 4.6 / SCALE };",
          },
        ],
      },
    ]);
    expect(added).toMatchObject({
      path: "apps/desktop/src/lib/websiteDemo.ts",
      isNew: true,
      additions: 1,
      deletions: 0,
    });
    expect(added?.hunks[0]?.lines.at(-1)).toEqual({
      kind: "no_newline",
      oldLine: null,
      newLine: null,
      text: "No newline at end of file",
    });
  });

  it("keeps each file's own diff text, for a session's edit rows", () => {
    const [changed] = parseUnifiedDiff(DIFF);
    expect(changed?.diff.startsWith("@@ -45,2 +45,3 @@")).toBe(true);
    expect(changed?.diff).toContain("+const SCALE = 0.75;");
    expect(changed?.diff).not.toContain("websiteDemo");
  });
});
