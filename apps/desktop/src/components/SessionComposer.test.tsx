// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { queryKeys } from "../api/queries";
import { openDialog } from "../lib/keyboardTargets";
import { SessionComposer } from "./SessionComposer";

vi.mock("../api", () => ({
  apiErrorOf: vi.fn(),
  backend: {
    pickFiles: vi.fn(() => Promise.resolve(null)),
    onFileDrag: vi.fn(() => Promise.resolve(() => undefined)),
    attachedImage: vi.fn((path: string) =>
      path.includes("broken")
        ? Promise.reject(new Error("unreadable"))
        : Promise.resolve(`data:image/png;base64,${path}`),
    ),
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

function Composer({ initial, onSubmit }: { initial: string[]; onSubmit: () => void }) {
  const [files, setFiles] = useState(initial);
  return (
    <QueryClientProvider client={queryClient}>
      <SessionComposer
        streamId="stream-1"
        provider="codex"
        text=""
        onTextChange={vi.fn()}
        files={files}
        setFiles={setFiles}
        choice={{ model: "gpt-6", effort: "medium" }}
        onChoiceChange={vi.fn()}
        onSubmit={onSubmit}
        placeholder="Ask"
        label="Prompt"
        action="Send"
        disabled={false}
        allowDefault
      />
    </QueryClientProvider>
  );
}

const click = (label: string) => {
  act(() => {
    document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)?.click();
  });
};

it("shows attached images as thumbnails, and other or unreadable files by name", async () => {
  act(() => {
    root.render(
      <Composer initial={["/a/shot.PNG", "/a/notes.txt", "/a/broken.png"]} onSubmit={vi.fn()} />,
    );
  });
  await vi.waitFor(() => {
    expect(host.querySelectorAll("img")).toHaveLength(1);
    expect(host.querySelectorAll(".session-file")).toHaveLength(2);
  });
  expect(host.textContent).toContain("notes.txt");
  expect(host.textContent).toContain("broken.png");

  click("Remove /a/shot.PNG");
  expect(host.querySelector("img")).toBeNull();
  expect(host.querySelectorAll(".session-file")).toHaveLength(2);
});

it("names an image that can't be decoded, until its data changes", async () => {
  act(() => {
    root.render(<Composer initial={["/a/shot.png"]} onSubmit={vi.fn()} />);
  });
  await vi.waitFor(() => {
    expect(host.querySelector("img")).not.toBeNull();
  });
  act(() => {
    host.querySelector("img")?.dispatchEvent(new Event("error"));
  });
  expect(host.querySelector("img")).toBeNull();
  expect(host.querySelector(".session-file")?.textContent).toContain("shot.png");

  const repaired = "data:image/png;base64,repaired";
  act(() => {
    queryClient.setQueryData(queryKeys.attachedImage("/a/shot.png"), repaired);
  });
  await vi.waitFor(() => {
    expect(host.querySelector("img")?.getAttribute("src")).toBe(repaired);
  });
  expect(host.querySelector(".session-file")).toBeNull();
});

it("opens a thumbnail's full image without sending, and closes it", async () => {
  const onSubmit = vi.fn();
  act(() => {
    root.render(<Composer initial={["/a/shot.png"]} onSubmit={onSubmit} />);
  });
  await vi.waitFor(() => {
    expect(host.querySelector("img")).not.toBeNull();
  });
  click("Preview shot.png");
  await vi.waitFor(() => {
    expect(openDialog()?.querySelector("img")?.getAttribute("src")).toBe(
      "data:image/png;base64,/a/shot.png",
    );
  });
  click("Close preview");
  await vi.waitFor(() => {
    expect(openDialog()).toBeNull();
  });
  expect(host.querySelector("img")).not.toBeNull();
  expect(onSubmit).not.toHaveBeenCalled();
});
