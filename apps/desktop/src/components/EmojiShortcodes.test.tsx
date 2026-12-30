// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { TextArea } from "./TextArea";
import { TextInput } from "./TextInput";

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  host.remove();
  vi.unstubAllGlobals();
});

function Area({ mono = false }: { mono?: boolean }) {
  const [value, setValue] = useState("");
  return <TextArea label="Note" value={value} onChange={setValue} mono={mono} />;
}

function Line({ noAutoCorrect = false }: { noAutoCorrect?: boolean }) {
  const [value, setValue] = useState("");
  return (
    <TextInput label="Title" value={value} onChange={setValue} noAutoCorrect={noAutoCorrect} />
  );
}

/** Types `text` into the field as one edit, ending with the caret after it. */
function type(
  field: HTMLInputElement | HTMLTextAreaElement,
  text: string,
  inputType = "insertText",
) {
  act(() => {
    field.setRangeText(text, field.value.length, field.value.length, "end");
    field.dispatchEvent(
      new InputEvent("input", { bubbles: true, data: text.slice(-1), inputType }),
    );
  });
}

function textArea(): HTMLTextAreaElement {
  const found = host.querySelector("textarea");
  if (!found) throw new Error("no textarea");
  return found;
}

function textInput(): HTMLInputElement {
  const found = host.querySelector("input");
  if (!found) throw new Error("no input");
  return found;
}

it("turns a typed shortcode into its emoji in a text area", () => {
  act(() => {
    root.render(<Area />);
  });
  const area = textArea();
  type(area, "ship it :100");
  type(area, ":");
  expect(area.value).toBe("ship it 💯");
  expect(area.selectionStart).toBe("ship it 💯".length);
  type(area, " :see-no-evil");
  type(area, ":");
  expect(area.value).toBe("ship it 💯 🙈");
});

it("turns a typed shortcode into its emoji in a text input", () => {
  act(() => {
    root.render(<Line />);
  });
  const input = textInput();
  type(input, ":rocket");
  type(input, ":");
  expect(input.value).toBe("🚀");
});

it("replaces only the shortcode through an undoable edit when the browser has one", () => {
  act(() => {
    root.render(<Area />);
  });
  const area = textArea();
  type(area, "ship it :100");
  const edits: { command: string; value: string; selected: string }[] = [];
  const execCommand = (command: string, _ui: boolean, value: string): boolean => {
    const { selectionStart, selectionEnd } = area;
    edits.push({ command, value, selected: area.value.slice(selectionStart, selectionEnd) });
    area.setRangeText(value, selectionStart, selectionEnd, "end");
    area.dispatchEvent(new InputEvent("input", { bubbles: true, data: value, inputType: command }));
    return true;
  };
  Object.defineProperty(document, "execCommand", { configurable: true, value: execCommand });
  try {
    type(area, ":");
  } finally {
    Reflect.deleteProperty(document, "execCommand");
  }
  expect(edits).toEqual([{ command: "insertText", value: "💯", selected: ":100:" }]);
  expect(area.value).toBe("ship it 💯");
  expect(area.selectionStart).toBe("ship it 💯".length);
});

it("leaves pasted shortcodes alone", () => {
  act(() => {
    root.render(<Area />);
  });
  const area = textArea();
  type(area, ":100:", "insertFromPaste");
  expect(area.value).toBe(":100:");
});

it("leaves code fields alone", () => {
  act(() => {
    root.render(
      <>
        <Area mono />
        <Line noAutoCorrect />
      </>,
    );
  });
  const area = textArea();
  type(area, ":100");
  type(area, ":");
  expect(area.value).toBe(":100:");
  const input = textInput();
  type(input, ":100");
  type(input, ":");
  expect(input.value).toBe(":100:");
});
