import { describe, expect, it } from "vitest";

import { droppedPathsText, shellEscapePath } from "./droppedPaths";

describe("shellEscapePath", () => {
  it("escapes spaces and shell characters", () => {
    expect(shellEscapePath("/tmp/My Shot (1).png")).toBe("/tmp/My\\ Shot\\ \\(1\\).png");
    expect(shellEscapePath("/tmp/a'b\"c$d&e;f.png")).toBe("/tmp/a\\'b\\\"c\\$d\\&e\\;f.png");
    expect(shellEscapePath("/tmp/back\\slash")).toBe("/tmp/back\\\\slash");
  });

  it("quotes line breaks without sending literal terminal line breaks", () => {
    expect(droppedPathsText(["/tmp/one\ntwo\rthree.png"])).toBe(
      "/tmp/one$'\\n'two$'\\r'three.png ",
    );
  });
});
