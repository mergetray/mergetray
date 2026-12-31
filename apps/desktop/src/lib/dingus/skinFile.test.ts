import { describe, expect, it } from "vitest";

import { MAX_FILE_BYTES, readSkinFile } from "./skinFile";

const file = (fields: Record<string, unknown>) =>
  JSON.stringify({
    format: "mergetray-dingus-skin",
    version: 1,
    name: "Orb",
    description: "A calm orb",
    source: "export default function skin() { return {}; }",
    picture: "data:image/png;base64,AAAA",
    ...fields,
  });

describe("readSkinFile", () => {
  it("reads a skin file's module", () => {
    expect(readSkinFile(file({}))).toEqual({
      source: "export default function skin() { return {}; }",
    });
  });

  it("says a file that isn't JSON isn't a skin, in the core's words", () => {
    expect(() => readSkinFile("not json {")).toThrow("That file isn't a Dingus skin.");
  });

  it("refuses a file in another format", () => {
    expect(() => readSkinFile(file({ format: "something-else" }))).toThrow(
      "That file isn't a Dingus skin.",
    );
    expect(() => readSkinFile("[1, 2]")).toThrow("That file isn't a Dingus skin.");
  });

  it("refuses a file from a newer MergeTray before trying it", () => {
    expect(() => readSkinFile(file({ version: 2 }))).toThrow(
      "That skin was made by a newer MergeTray. Update MergeTray to use it.",
    );
  });

  it("refuses a file without a module", () => {
    expect(() => readSkinFile(file({ source: 42 }))).toThrow("That file isn't a Dingus skin.");
  });

  it("refuses a file missing what the core needs, as the core would", () => {
    for (const missing of ["name", "picture"]) {
      expect(() => readSkinFile(file({ [missing]: undefined }))).toThrow(
        "That file isn't a Dingus skin.",
      );
    }
    expect(() => readSkinFile(file({ description: 7 }))).toThrow("That file isn't a Dingus skin.");
    // A version that isn't a whole number doesn't read as a skin at all.
    expect(() => readSkinFile(file({ version: "1" }))).toThrow("That file isn't a Dingus skin.");
  });

  it("takes a file without a description, as the core does", () => {
    expect(readSkinFile(file({ description: undefined })).source).toContain("export default");
  });

  it("refuses a file larger than the core takes", () => {
    const huge = file({ description: "x".repeat(MAX_FILE_BYTES) });
    expect(() => readSkinFile(huge)).toThrow("That file is too large to be a skin.");
  });
});
