import { describe, expect, it } from "vitest";

import { arranged, docText, joinSections, withDoc } from "./issueSections";

describe("issue sections in a stream's context", () => {
  it("keeps section markers inside code fences as literal document text", () => {
    for (const fence of ["```", "~~~~", "````"]) {
      const doc = `${fence}markdown\n<!-- mergetray:issue acme/app#2 -->\nExample.\n${fence}${fence.charAt(0)}`;
      expect(docText(doc, null, [])).toBe(doc);
      const intent = joinSections("", [
        ["acme/app#1", doc],
        ["acme/app#2", "Second."],
      ]);
      expect(docText(intent, "acme/app#1", ["acme/app#1", "acme/app#2"])).toBe(doc);
      expect(docText(intent, "acme/app#2", ["acme/app#1", "acme/app#2"])).toBe("Second.");
      expect(withDoc(intent, "acme/app#2", "Edited.", ["acme/app#1", "acme/app#2"])).toBe(
        joinSections("", [
          ["acme/app#1", doc],
          ["acme/app#2", "Edited."],
        ]),
      );
    }
  });
});

const mark = (key: string) => `<!-- mergetray:issue ${key} -->`;

describe("saving a doc in a stream's context", () => {
  it("never drops the stream's own doc or an unlinked issue's", () => {
    const intent = `Notes.\n\n${mark("a#1")}\nOne.\n\n${mark("a#2")}\nTwo.`;
    expect(withDoc(intent, "a#3", "Three.", ["a#2", "a#3"])).toBe(
      `${mark("a#2")}\nNotes.\n\nOne.\n\nTwo.\n\n${mark("a#3")}\nThree.`,
    );
  });
});

describe("unlinking an issue", () => {
  it("keeps an unlinked issue's doc through the next edit of the first issue", () => {
    const intent = joinSections("", [
      ["a#1", "First."],
      ["a#2", "Second."],
    ]);
    const after = arranged(intent, ["a#1"]);
    const reloaded = docText(after, "a#1", ["a#1"]);
    expect(reloaded).toBe("First.\n\nSecond.");
    expect(docText(withDoc(after, "a#1", `${reloaded} More.`, ["a#1"]), "a#1", ["a#1"])).toBe(
      "First.\n\nSecond. More.",
    );
  });
});
