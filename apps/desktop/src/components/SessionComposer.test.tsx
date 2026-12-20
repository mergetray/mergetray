// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { SessionComposer } from "./SessionComposer";

vi.mock("../api", () => ({
  apiErrorOf: vi.fn(),
  backend: {
    pickFiles: vi.fn(() => Promise.resolve(null)),
    onFileDrag: vi.fn(() => Promise.resolve(() => undefined)),
    promptItems: vi.fn(() => Promise.resolve([])),
  },
}));

vi.mock("../api/queries", async (original) => ({
  ...(await original<typeof import("../api/queries")>()),
  useModels: () => ({
    data: [
      {
        id: "gpt-6",
        displayName: "GPT-6",
        resolvedId: null,
        isDefault: true,
        efforts: ["low", "medium", "high", "xhigh"],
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
  vi.restoreAllMocks();
});

it("keeps Send the only solid action, after a ghost Queue and an outlined Stop, and standardizes effort and approval picker prefixes", () => {
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <SessionComposer
          streamId="stream-1"
          provider="codex"
          text="Continue"
          onTextChange={vi.fn()}
          files={[]}
          setFiles={vi.fn()}
          choice={{ model: "gpt-6", effort: "medium", approvalLevel: "codex_auto" }}
          onChoiceChange={vi.fn()}
          onSubmit={vi.fn()}
          onQueue={vi.fn()}
          onInterrupt={vi.fn()}
          placeholder="Steer Codex while it works…"
          label="Follow-up"
          action="Steer Codex"
          disabled={false}
          allowDefault={false}
        />
      </QueryClientProvider>,
    );
  });

  const actions = [...host.querySelectorAll<HTMLButtonElement>(".composer-actions > button")].map(
    (button) => ({
      className: [...button.classList].find((name) => name.startsWith("composer-")),
      variant: button.getAttribute("data-variant"),
    }),
  );
  expect(actions).toEqual([
    { className: "composer-queue", variant: "ghost" },
    { className: "composer-stop", variant: "outline" },
    { className: "composer-send", variant: "solid" },
  ]);

  const effortButton = host.querySelector<HTMLButtonElement>(
    'button[aria-label="Reasoning effort"]',
  );
  const approvalButton = host.querySelector<HTMLButtonElement>('button[aria-label="Approval"]');
  expect(effortButton?.textContent.trim()).toBe("Effort · Medium");
  expect(approvalButton?.textContent.trim()).toBe("Approval · Auto in workspace");
});
