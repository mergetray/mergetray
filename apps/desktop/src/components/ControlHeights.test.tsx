// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { ApprovalPicker, SessionOptions } from "./ApprovalPicker";
import { Field } from "./Field";
import { IconButton } from "./IconButton";
import { CloseIcon } from "./Icons";
import { ModelPicker } from "./ModelPicker";
import { SegmentedControl } from "./SegmentedControl";
import { Select } from "./Select";

vi.mock("../api/queries", async (original) => ({
  ...(await original<typeof import("../api/queries")>()),
  useModels: () => ({
    data: [
      {
        id: "gpt-6",
        displayName: "GPT-6",
        resolvedId: null,
        isDefault: true,
        efforts: ["low", "medium", "high"],
        defaultEffort: "medium",
      },
    ],
  }),
  useSettings: () => ({
    data: { hiddenModels: [], modelSelections: [], approvalLevels: [] },
  }),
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
  vi.unstubAllGlobals();
});

function render(node: ReactNode) {
  act(() => {
    root.render(<QueryClientProvider client={queryClient}>{node}</QueryClientProvider>);
  });
  return host;
}

it("defaults Select and SegmentedControl to 32px inside Field and 28px outside Field", () => {
  const container = render(
    <div>
      <Select
        label="Toolbar filter"
        value="all"
        onChange={vi.fn()}
        options={[{ value: "all", label: "All" }]}
      />
      <SegmentedControl
        label="Toolbar status"
        value="a"
        onChange={vi.fn()}
        options={[
          { value: "a", label: "A" },
          { value: "b", label: "B" },
        ]}
      />
      <Field label="Form select">
        <Select
          label="Form select"
          value="all"
          onChange={vi.fn()}
          options={[{ value: "all", label: "All" }]}
        />
      </Field>
      <Field label="Form mode">
        <SegmentedControl
          label="Form mode"
          value="a"
          onChange={vi.fn()}
          options={[
            { value: "a", label: "A" },
            { value: "b", label: "B" },
          ]}
        />
      </Field>
    </div>,
  );

  const selects = [
    ...container.querySelectorAll<HTMLButtonElement>("button[aria-haspopup='listbox']"),
  ];
  expect(selects).toHaveLength(2);
  expect(selects[0]?.style.height).toBe("28px");
  expect(selects[1]?.style.height).toBe("32px");

  const groups = [...container.querySelectorAll<HTMLElement>("[role='radiogroup']")];
  expect(groups).toHaveLength(2);
  expect(groups[0]?.style.height).toBe("28px");
  expect(groups[1]?.style.height).toBe("32px");
});

it("forwards size to ApprovalPicker and SessionOptions for 32px forms and 28px toolbars", () => {
  const container = render(
    <div>
      <div data-testid="toolbar-options">
        <SessionOptions
          provider="codex"
          choice={{ model: "gpt-6", effort: "medium", approvalLevel: "codex_auto" }}
          onChange={vi.fn()}
          allowDefault
          disabled={false}
        />
      </div>
      <div data-testid="dialog-options">
        <SessionOptions
          size="large"
          provider="codex"
          choice={{ model: "gpt-6", effort: "medium", approvalLevel: "codex_auto" }}
          onChange={vi.fn()}
          allowDefault
          disabled={false}
        />
      </div>
      <div data-testid="settings-approval">
        <ApprovalPicker size="large" provider="codex" value="codex_auto" onChange={vi.fn()} />
      </div>
    </div>,
  );

  const toolbarButtons = [
    ...container.querySelectorAll<HTMLButtonElement>(
      "[data-testid='toolbar-options'] button[aria-haspopup='listbox']",
    ),
  ];
  expect(toolbarButtons).toHaveLength(3);
  for (const button of toolbarButtons) expect(button.style.height).toBe("28px");

  const dialogButtons = [
    ...container.querySelectorAll<HTMLButtonElement>(
      "[data-testid='dialog-options'] button[aria-haspopup='listbox']",
    ),
  ];
  expect(dialogButtons).toHaveLength(3);
  for (const button of dialogButtons) expect(button.style.height).toBe("32px");

  const settingsApproval = container.querySelector<HTMLButtonElement>(
    "[data-testid='settings-approval'] button[aria-haspopup='listbox']",
  );
  expect(settingsApproval?.style.height).toBe("32px");
});

it("supports 32px large IconButton for inline buttons paired with 32px form controls", () => {
  const container = render(
    <IconButton size="large" label="Remove">
      <CloseIcon />
    </IconButton>,
  );
  const button = container.querySelector<HTMLButtonElement>("button");
  expect(button?.style.height).toBe("32px");
  expect(button?.style.width).toBe("32px");
});

it("defaults ModelPicker and SessionOptions to 32px inside Field and 28px outside Field", () => {
  const container = render(
    <div>
      <div data-testid="outside-model">
        <ModelPicker
          provider="codex"
          value={{ model: "gpt-6", effort: "medium" }}
          allowDefault
          onChange={vi.fn()}
        />
      </div>
      <div data-testid="inside-model">
        <Field label="Model">
          <ModelPicker
            provider="codex"
            value={{ model: "gpt-6", effort: "medium" }}
            allowDefault
            onChange={vi.fn()}
          />
        </Field>
      </div>
      <div data-testid="inside-options">
        <Field label="Session options">
          <SessionOptions
            provider="codex"
            choice={{ model: "gpt-6", effort: "medium", approvalLevel: "codex_auto" }}
            onChange={vi.fn()}
            allowDefault
            disabled={false}
          />
        </Field>
      </div>
    </div>,
  );

  const outsideModel = [
    ...container.querySelectorAll<HTMLButtonElement>(
      "[data-testid='outside-model'] button[aria-haspopup='listbox']",
    ),
  ];
  expect(outsideModel).toHaveLength(2);
  for (const button of outsideModel) expect(button.style.height).toBe("28px");

  const insideModel = [
    ...container.querySelectorAll<HTMLButtonElement>(
      "[data-testid='inside-model'] button[aria-haspopup='listbox']",
    ),
  ];
  expect(insideModel).toHaveLength(2);
  for (const button of insideModel) expect(button.style.height).toBe("32px");
  expect(insideModel.map((button) => button.getAttribute("aria-label"))).toEqual([
    "Model",
    "Reasoning effort",
  ]);

  const insideOptions = [
    ...container.querySelectorAll<HTMLButtonElement>(
      "[data-testid='inside-options'] button[aria-haspopup='listbox']",
    ),
  ];
  expect(insideOptions).toHaveLength(3);
  for (const button of insideOptions) expect(button.style.height).toBe("32px");
  expect(insideOptions.map((button) => button.getAttribute("aria-label"))).toEqual([
    "Model",
    "Reasoning effort",
    "Approval",
  ]);
});
