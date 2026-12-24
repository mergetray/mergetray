import { expect, it } from "vitest";
import type { ModelOption } from "../bindings/ModelOption";
import { effortLabel, findModel, modelLabel, modelOptions } from "./modelOptions";

const models: ModelOption[] = [
  {
    id: "gpt-6",
    displayName: "GPT-6",
    resolvedId: null,
    isDefault: true,
    efforts: ["low"],
    defaultEffort: "low",
  },
  {
    id: "other",
    displayName: "Other",
    resolvedId: null,
    isDefault: false,
    efforts: [],
    defaultEffort: null,
  },
];

it("names a current model by the alias that stands for it", () => {
  const aliases: ModelOption[] = [
    {
      id: "opus",
      displayName: "Opus 5.5",
      resolvedId: "claude-opus-5-5",
      isDefault: true,
      efforts: ["high"],
      defaultEffort: null,
    },
    {
      id: "haiku",
      displayName: "Haiku 5.5",
      resolvedId: "claude-haiku-5-5",
      isDefault: false,
      efforts: [],
      defaultEffort: null,
    },
  ];
  // The session's own id stays the value, so a follow-up doesn't change the model.
  expect(modelOptions(aliases, [], "claude_code", "claude-opus-5-5", false)).toEqual([
    { value: "claude-opus-5-5", label: "Opus 5.5" },
    { value: "haiku", label: "Haiku 5.5" },
  ]);
  // A context variant the alias doesn't mean is its own choice, named for the variant,
  // so picking the plain alias visibly drops it.
  expect(modelOptions(aliases, [], "claude_code", "claude-opus-5-5[1m]", false)).toEqual([
    { value: "claude-opus-5-5[1m]", label: "Opus 5.5 (1M)" },
    { value: "opus", label: "Opus 5.5" },
    { value: "haiku", label: "Haiku 5.5" },
  ]);
  const longOpus = aliases.map((model) =>
    model.id === "opus" ? { ...model, resolvedId: "claude-opus-5-5[1m]" } : model,
  );
  expect(modelOptions(longOpus, [], "claude_code", "claude-opus-5-5[1m]", false)).toEqual([
    { value: "claude-opus-5-5[1m]", label: "Opus 5.5" },
    { value: "haiku", label: "Haiku 5.5" },
  ]);
  // And the reverse: a standard session under an alias that means 1M.
  expect(modelOptions(longOpus, [], "claude_code", "claude-opus-5-5", false)).toEqual([
    { value: "claude-opus-5-5", label: "Opus 5.5 (standard)" },
    { value: "opus", label: "Opus 5.5" },
    { value: "haiku", label: "Haiku 5.5" },
  ]);
  // A shortlist names aliases, so the alias decides whether the variant shows.
  expect(
    modelOptions(aliases, [], "claude_code", "claude-opus-5-5[1m]", false, [
      { provider: "claude_code", models: ["opus"] },
    ]),
  ).toEqual([
    { value: "claude-opus-5-5[1m]", label: "Opus 5.5 (1M)" },
    { value: "opus", label: "Opus 5.5" },
  ]);
  expect(
    modelOptions(aliases, [], "claude_code", "claude-opus-5-5[1m]", false, [
      { provider: "claude_code", models: ["haiku"] },
    ]),
  ).toEqual([{ value: "haiku", label: "Haiku 5.5" }]);
  // A model no alias means today is a choice of its own, with a readable name.
  expect(modelOptions(aliases, [], "claude_code", "claude-opus-5-1", false)).toEqual([
    { value: "claude-opus-5-1", label: "Opus 5.1" },
    { value: "opus", label: "Opus 5.5" },
    { value: "haiku", label: "Haiku 5.5" },
  ]);
  // Hiding the alias hides the model it stands for.
  expect(
    modelOptions(
      aliases,
      [{ provider: "claude_code", model: "opus" }],
      "claude_code",
      "claude-opus-5-5",
      false,
    ),
  ).toEqual([{ value: "haiku", label: "Haiku 5.5" }]);
  expect(
    modelOptions(
      aliases,
      [{ provider: "claude_code", model: "opus" }],
      "claude_code",
      "claude-opus-5-5[1m]",
      false,
    ),
  ).toEqual([{ value: "haiku", label: "Haiku 5.5" }]);
  expect(findModel(aliases, "claude-opus-5-5[1m]")?.id).toBe("opus");
  expect(findModel(aliases, "haiku")?.id).toBe("haiku");
  expect(findModel(aliases, "claude-opus-5-1")).toBeUndefined();
  // A hidden current model stays out of the menu, but the closed menu still names it.
  expect(modelLabel(aliases, "claude-opus-5-5")).toBe("Opus 5.5");
  expect(modelLabel(aliases, "claude-opus-5-5[1m]")).toBe("Opus 5.5 (1M)");
  expect(modelLabel(aliases, "haiku")).toBe("Haiku 5.5");
  expect(modelLabel(aliases, "claude-opus-5-1")).toBe("Opus 5.1");
  expect(modelLabel(models, "gpt-6")).toBe("GPT-6");
});

it("formats reasoning effort names in plain sentence case", () => {
  expect(effortLabel("off")).toBe("Off");
  expect(effortLabel("minimal")).toBe("Minimal");
  expect(effortLabel("low")).toBe("Low");
  expect(effortLabel("medium")).toBe("Medium");
  expect(effortLabel("high")).toBe("High");
  expect(effortLabel("xhigh")).toBe("Extra high");
  expect(effortLabel("max")).toBe("Max");
  expect(effortLabel("turbo")).toBe("Turbo");
});

it("names Claude models missing from the list, and leaves other ids alone", () => {
  expect(modelLabel([], "claude-opus-5-6")).toBe("Opus 5.6");
  expect(modelLabel([], "claude-opus-5-6[1m]")).toBe("Opus 5.6 (1M)");
  expect(modelLabel([], "claude-sonnet-5")).toBe("Sonnet 5");
  expect(modelLabel([], "claude-haiku-4-5-20251001")).toBe("Haiku 4.5");
  expect(modelLabel([], "claude-opus-4-6-thinking")).toBeUndefined();
  expect(modelLabel([], "anthropic/claude-opus-5-6")).toBeUndefined();
  expect(modelLabel([], "gpt-6")).toBeUndefined();
  expect(modelLabel([], null)).toBeUndefined();
});
