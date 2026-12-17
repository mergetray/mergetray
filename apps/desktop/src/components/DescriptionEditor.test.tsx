// @vitest-environment happy-dom
import { act, createRef, useState, type RefObject } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { handleSubmitShortcut } from "../lib/submitShortcut";
import { Button } from "./Button";
import { DescriptionEditor, type DescriptionEditorHandle } from "./DescriptionEditor";
import { Modal } from "./Modal";

// A table: its cells take edits without a caret, which the test DOM can't place in a paragraph.
const TABLE = "| A | B |\n| --- | --- |\n| 1 | 2 |";
const EDITED = "| A | B |\n| --- | --- |\n| 10 | 2 |";
// A loose list: the Preview can't edit it without making it tight, so it's read-only there.
const LOOSE = "- One\n\n- Two";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

async function settle() {
  for (let i = 0; i < 4; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }
}

async function waitPastDebounce() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 300));
  });
}

/** A description, and a button that replaces it from outside, as "Use the agent’s draft" does. */
function Description({
  initial,
  handle,
  replacement,
  onChange,
}: {
  initial: string;
  handle: RefObject<DescriptionEditorHandle | null>;
  replacement: string;
  onChange: (value: string) => void;
}) {
  const [value, setValue] = useState(initial);
  return (
    <>
      <button
        type="button"
        className="replace"
        onClick={() => {
          setValue(replacement);
        }}
      >
        Replace
      </button>
      <DescriptionEditor
        ref={handle}
        label="Pull request description"
        placeholder="Description (optional)"
        value={value}
        onChange={(next) => {
          onChange(next);
          setValue(next);
        }}
      />
    </>
  );
}

async function mount({
  onCreate = vi.fn(),
  onClose = vi.fn(),
  onChange = vi.fn(),
  replacement = "Replaced",
  initial = TABLE,
} = {}) {
  const handle = createRef<DescriptionEditorHandle>();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  document.addEventListener("keydown", handleSubmitShortcut);
  act(() => {
    root.render(
      <Modal
        open
        title="Create pull request"
        size="large"
        onClose={onClose}
        footer={
          <Button variant="solid" className="button-primary" onClick={onCreate}>
            Create PR
          </Button>
        }
      >
        <Description
          initial={initial}
          handle={handle}
          replacement={replacement}
          onChange={onChange}
        />
      </Modal>,
    );
  });
  await settle();
  return {
    handle,
    onChange,
    onCreate,
    onClose,
    cleanup: () => {
      document.removeEventListener("keydown", handleSubmitShortcut);
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

/** Type into the table's first body cell, as the Preview's editor sees it: reported only after its debounce. */
function editCell() {
  const cell = [...document.querySelectorAll<HTMLElement>(".cell")].find(
    (c) => c.textContent === "1",
  );
  expect(cell).toBeDefined();
  if (!cell) return;
  cell.textContent = "10";
  act(() => {
    cell.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function replace() {
  act(() => {
    document.querySelector<HTMLElement>(".replace")?.click();
  });
}

function tab(label: string): HTMLElement | undefined {
  return [...document.querySelectorAll<HTMLElement>("[role='tab']")].find(
    (t) => t.textContent.trim() === label,
  );
}

it("opens in Preview, editable", async () => {
  const { cleanup } = await mount();
  expect(tab("Preview")?.getAttribute("aria-selected")).toBe("true");
  expect(document.querySelector(".description-frame .ed")).not.toBeNull();
  expect(document.querySelector("textarea")).toBeNull();
  cleanup();
});

it("keeps an edit made in Preview when switching to Markdown before it's reported", async () => {
  const { cleanup } = await mount();
  editCell();
  act(() => {
    tab("Markdown")?.click();
  });
  await settle();
  expect(document.querySelector("textarea")?.value).toBe(EDITED);
  cleanup();
});

it("hands over an edit the Preview hasn't reported yet", async () => {
  const { handle, cleanup } = await mount();
  editCell();
  expect(handle.current?.current()).toBe(EDITED);
  cleanup();
});

it("runs the dialog's main action on ⌘↩ in Preview, without editing the description", async () => {
  const { handle, onCreate, cleanup } = await mount();
  const cell = document.querySelector<HTMLElement>(".cell");
  cell?.focus();
  act(() => {
    cell?.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        metaKey: true,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  expect(onCreate).toHaveBeenCalledTimes(1);
  expect(handle.current?.current()).toBe(TABLE);
  cleanup();
});

it("closes the dialog on Escape from a table cell in Preview", async () => {
  const { onClose, cleanup } = await mount();
  const cell = document.querySelector<HTMLElement>(".cell");
  cell?.focus();
  act(() => {
    cell?.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
  });
  await settle();
  expect(onClose).toHaveBeenCalledTimes(1);
  cleanup();
});

it("drops an edit the Preview hasn't reported when the description is replaced", async () => {
  const { handle, onChange, cleanup } = await mount();
  editCell();
  replace();
  await waitPastDebounce();
  expect(onChange).not.toHaveBeenCalled();
  expect(handle.current?.current()).toBe("Replaced");
  cleanup();
});

it("drops an edit the Preview hasn't reported when the replacement makes it read-only", async () => {
  const { handle, onChange, cleanup } = await mount({ replacement: LOOSE });
  editCell();
  replace();
  await settle();
  await waitPastDebounce();
  expect(document.querySelector(".description-frame .ed")).toBeNull();
  expect(onChange).not.toHaveBeenCalled();
  expect(handle.current?.current()).toBe(LOOSE);
  cleanup();
});

it("edits a compact table in Preview, and the Markdown tab shows what it wrote", async () => {
  const compact = "| A | B |\n|---|---|\n| 1 | 2 |";
  const { onChange, cleanup } = await mount({ initial: compact });
  expect(document.querySelector(".description-frame .ed")).not.toBeNull();
  editCell();
  await waitPastDebounce();
  expect(onChange).toHaveBeenLastCalledWith(EDITED);
  act(() => {
    tab("Markdown")?.click();
  });
  await settle();
  expect(document.querySelector("textarea")?.value).toBe(EDITED);
  cleanup();
});
