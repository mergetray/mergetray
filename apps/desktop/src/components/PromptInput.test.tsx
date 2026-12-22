// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { PromptInput } from "./PromptInput";

vi.mock("../api", () => ({
  apiErrorOf: vi.fn(),
  backend: {
    promptItems: vi.fn(() => Promise.resolve([])),
  },
}));

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  queryClient.clear();
  host.remove();
  vi.restoreAllMocks();
});

const suggestion = { turnId: "turn-1", text: "Compare the approaches before implementing." };

function Harness({ initial, onChange }: { initial: string; onChange: (value: string) => void }) {
  const [value, setValue] = useState(initial);
  return (
    <PromptInput
      streamId="stream-1"
      provider="claude_code"
      onFile={vi.fn()}
      suggestion={suggestion}
      label="Follow-up"
      value={value}
      onChange={(next) => {
        onChange(next);
        setValue(next);
      }}
    />
  );
}

function render(initial = "") {
  const onChange = vi.fn();
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <Harness initial={initial} onChange={onChange} />
      </QueryClientProvider>,
    );
  });
  const textarea = host.querySelector("textarea");
  if (textarea === null) throw new Error("no textarea");
  return { onChange, textarea };
}

function press(target: HTMLTextAreaElement, key: string, init: KeyboardEventInit = {}) {
  const event = new KeyboardEvent("keydown", { ...init, key, bubbles: true, cancelable: true });
  act(() => {
    target.dispatchEvent(event);
  });
  return event;
}

const hint = () => host.querySelector(".composer-hint")?.textContent ?? null;

it("accepts a suggested prompt with the right arrow", () => {
  const { onChange, textarea } = render();
  expect(textarea.placeholder).toBe(suggestion.text);
  expect(hint()).toBe("Suggested follow-up · Tab or → to accept · Esc to dismiss");

  const event = press(textarea, "ArrowRight");

  expect(event.defaultPrevented).toBe(true);
  expect(onChange).toHaveBeenCalledWith(suggestion.text);
  expect(textarea.value).toBe(suggestion.text);
  expect(hint()).toBeNull();
});

it("still accepts a suggested prompt with Tab", () => {
  const { onChange, textarea } = render();
  const event = press(textarea, "Tab");
  expect(event.defaultPrevented).toBe(true);
  expect(onChange).toHaveBeenCalledWith(suggestion.text);
  expect(hint()).toBeNull();
});

it("leaves the right arrow alone once the suggestion is dismissed", () => {
  const { onChange, textarea } = render();
  press(textarea, "Escape");
  expect(hint()).toBeNull();
  expect(onChange).not.toHaveBeenCalled();

  const event = press(textarea, "ArrowRight");
  expect(event.defaultPrevented).toBe(false);
  expect(onChange).not.toHaveBeenCalled();
});

it.each([
  ["Shift", { shiftKey: true }],
  ["Option", { altKey: true }],
  ["Command", { metaKey: true }],
  ["Control", { ctrlKey: true }],
])("leaves %s+right arrow alone while a suggestion is shown", (_name, modifiers) => {
  const { onChange, textarea } = render();
  const event = press(textarea, "ArrowRight", modifiers);
  expect(event.defaultPrevented).toBe(false);
  expect(onChange).not.toHaveBeenCalled();
  expect(hint()).toBe("Suggested follow-up · Tab or → to accept · Esc to dismiss");
});

it("leaves the right arrow alone when the composer has text", () => {
  const { onChange, textarea } = render("Draft");
  expect(hint()).toBeNull();
  const event = press(textarea, "ArrowRight");
  expect(event.defaultPrevented).toBe(false);
  expect(onChange).not.toHaveBeenCalled();
});
