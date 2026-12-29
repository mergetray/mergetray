import { afterEach, expect, it } from "vitest";

import { cancelCodeFile, requestCodeFile, takeCodeFile } from "./codeFocus";

const always = () => true;

afterEach(() => {
  cancelCodeFile("a");
  cancelCodeFile("b");
});

it("gives a file only to the stream that asked for it", () => {
  requestCodeFile("a", "src/app.ts");
  expect(takeCodeFile("b", always)).toBeNull();
  expect(takeCodeFile("a", always)).toBe("src/app.ts");
  expect(takeCodeFile("a", always)).toBeNull();
});

it("keeps the request until its file is there", () => {
  requestCodeFile("a", "src/app.ts");
  expect(takeCodeFile("a", () => false)).toBeNull();
  expect(takeCodeFile("a", (path) => path === "src/app.ts")).toBe("src/app.ts");
});

it("drops a request when its stream closes, but not another stream's", () => {
  requestCodeFile("a", "src/app.ts");
  cancelCodeFile("b");
  cancelCodeFile("a");
  expect(takeCodeFile("a", always)).toBeNull();
  requestCodeFile("b", "src/b.ts");
  cancelCodeFile("a");
  expect(takeCodeFile("b", always)).toBe("src/b.ts");
});
