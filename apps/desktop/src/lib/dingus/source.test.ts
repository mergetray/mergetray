import { describe, expect, it } from "vitest";

import cases from "../../../../../crates/core/src/dingus_skins/source_cases.json?raw";
import { sourceFindings, sourceProblems } from "./source";

interface Case {
  name: string;
  source: string;
  problems: string[];
}

const isCase = (value: unknown): value is Case =>
  typeof value === "object" &&
  value !== null &&
  typeof Reflect.get(value, "name") === "string" &&
  typeof Reflect.get(value, "source") === "string" &&
  Array.isArray(Reflect.get(value, "problems"));

/** The same cases the core runs (`crates/core/src/dingus_skins/source.rs`). */
const parsed: unknown = JSON.parse(cases);
const shared: Case[] = Array.isArray(parsed) ? parsed.filter(isCase) : [];

const SKIN = "export default function skin(context) { return {}; }";

describe("sourceFindings", () => {
  it("reads every shared case", () => {
    expect(shared.length).toBeGreaterThan(20);
  });

  it.each(shared.map((example) => [example.name, example] as const))("%s", (_name, example) => {
    expect(sourceFindings(example.source)).toEqual(example.problems);
  });

  it("refuses a module larger than a skin can be", () => {
    expect(sourceFindings(`${SKIN}\n//${"x".repeat(300 * 1024)}`)).toEqual(["too_large"]);
  });
});

describe("sourceProblems", () => {
  it("says what's wrong in words", () => {
    expect(sourceProblems(SKIN)).toEqual([]);
    expect(sourceProblems(`const fs = require("fs");\n${SKIN}`)).toEqual([
      "The module calls `require`. Skins get three.js from their context and load nothing.",
    ]);
  });
});
