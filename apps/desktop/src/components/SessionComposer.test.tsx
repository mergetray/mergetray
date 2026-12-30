// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { queryKeys, StreamDeviceProvider } from "../api/queries";
import { openDialog } from "../lib/keyboardTargets";
import { SessionComposer } from "./SessionComposer";

const { dragListeners, mockBackend } = vi.hoisted(() => {
  const dragListeners: ((
    event:
      | { type: "over"; x: number; y: number }
      | { type: "drop"; paths: string[]; x: number; y: number }
      | { type: "leave" },
  ) => void)[] = [];
  return {
    dragListeners,
    mockBackend: {
      dispatch: vi.fn(),
      pickFiles: vi.fn<() => Promise<string[] | null>>(() => Promise.resolve(null)),
      onFileDrag: vi.fn(
        (
          listener: (
            event:
              | { type: "over"; x: number; y: number }
              | { type: "drop"; paths: string[]; x: number; y: number }
              | { type: "leave" },
          ) => void,
        ) => {
          dragListeners.push(listener);
          return Promise.resolve(() => {
            const index = dragListeners.indexOf(listener);
            if (index >= 0) dragListeners.splice(index, 1);
          });
        },
      ),
      clipboardFilePaths: vi.fn<() => Promise<string[]>>(() => Promise.resolve([])),
      uploadStreamFile: vi.fn((_streamId: string, path: string) =>
        Promise.resolve(`/remote/stream-files/${path.split("/").at(-1) ?? "file"}`),
      ),
      attachedImage: vi.fn((path: string) =>
        path.includes("broken")
          ? Promise.reject(new Error("unreadable"))
          : Promise.resolve(`data:image/png;base64,${path}`),
      ),
      promptItems: vi.fn(() => Promise.resolve([])),
    },
  };
});

vi.mock("../api", () => ({
  apiErrorOf: vi.fn((error: unknown) => ({
    kind: "invalid",
    message: error instanceof Error ? error.message : String(error),
    detail: null,
    existingStreamId: null,
    existingRepositoryId: null,
  })),
  backend: mockBackend,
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
  dragListeners.length = 0;
  vi.clearAllMocks();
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

it("uploads picked, dropped, and pasted Finder files to the remote host for remote streams", async () => {
  mockBackend.pickFiles.mockResolvedValueOnce(["/Users/laptop/picked.txt"]);
  mockBackend.clipboardFilePaths.mockResolvedValueOnce(["/Users/laptop/pasted.txt"]);

  function RemoteComposer() {
    const [files, setFiles] = useState<string[]>([]);
    return (
      <QueryClientProvider client={queryClient}>
        <StreamDeviceProvider deviceId="dev-studio">
          <SessionComposer
            streamId="stream-remote"
            provider="codex"
            text=""
            onTextChange={vi.fn()}
            files={files}
            setFiles={setFiles}
            choice={{ model: "gpt-6", effort: "medium" }}
            onChoiceChange={vi.fn()}
            onSubmit={vi.fn()}
            placeholder="Ask"
            label="Prompt"
            action="Send"
            disabled={false}
            allowDefault
          />
        </StreamDeviceProvider>
      </QueryClientProvider>
    );
  }

  act(() => {
    root.render(<RemoteComposer />);
  });
  await vi.waitFor(() => {
    expect(dragListeners.length).toBeGreaterThan(0);
  });

  // 1. File picker uploads to remote host.
  click("Attach files");
  await vi.waitFor(() => {
    expect(mockBackend.uploadStreamFile).toHaveBeenCalledWith(
      "stream-remote",
      "/Users/laptop/picked.txt",
      "dev-studio",
    );
    expect(host.textContent).toContain("picked.txt");
  });

  // 2. Drag-and-drop uploads to remote host.
  const form = host.querySelector("form");
  expect(form).not.toBeNull();
  if (form) {
    vi.spyOn(form, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 200,
      bottom: 200,
      width: 200,
      height: 200,
      x: 0,
      y: 0,
      toJSON: () => undefined,
    });
  }
  act(() => {
    dragListeners.at(-1)?.({ type: "drop", paths: ["/Users/laptop/dropped.txt"], x: 50, y: 50 });
  });
  await vi.waitFor(() => {
    expect(mockBackend.uploadStreamFile).toHaveBeenCalledWith(
      "stream-remote",
      "/Users/laptop/dropped.txt",
      "dev-studio",
    );
    expect(host.textContent).toContain("dropped.txt");
  });

  // 3. Pasted Finder files upload to remote host.
  const textarea = host.querySelector("textarea");
  expect(textarea).not.toBeNull();
  const clipboardData = new DataTransfer();
  clipboardData.items.add(new File(["icon"], "pasted.txt", { type: "text/plain" }));
  act(() => {
    textarea?.dispatchEvent(
      new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData }),
    );
  });
  await vi.waitFor(() => {
    expect(mockBackend.uploadStreamFile).toHaveBeenCalledWith(
      "stream-remote",
      "/Users/laptop/pasted.txt",
      "dev-studio",
    );
    expect(host.textContent).toContain("pasted.txt");
  });

  // 4. Pasting a raw clipboard image (not a Finder file) uploads bytes via upload_stream_file.
  mockBackend.clipboardFilePaths.mockResolvedValueOnce([]);
  mockBackend.dispatch.mockResolvedValueOnce({
    type: "stream_file_uploaded",
    stream: {
      id: "stream-remote",
      title: "Remote",
      intent: "",
      repositoryId: null,
      parentId: null,
      origin: "user",
      attention: "active",
      snoozedUntil: null,
      snoozedAt: null,
      snoozeScope: null,
      wokenAt: null,
      parentRelation: "work",
      closure: null,
      note: null,
      workType: null,
      kind: "delivery",
      pinnedAt: null,
      deviceId: "dev-studio",
      createdAt: 0,
      updatedAt: 0,
    },
    path: "/remote/stream-files/pasted-image.png",
  });
  const imageClipboard = new DataTransfer();
  imageClipboard.items.add(new File([new Uint8Array([1, 2, 3])], "", { type: "image/png" }));
  act(() => {
    textarea?.dispatchEvent(
      new ClipboardEvent("paste", {
        bubbles: true,
        cancelable: true,
        clipboardData: imageClipboard,
      }),
    );
  });
  await vi.waitFor(() => {
    expect(mockBackend.dispatch).toHaveBeenCalledWith(
      {
        type: "upload_stream_file",
        streamId: "stream-remote",
        fileName: "pasted-image.png",
        dataBase64: "AQID",
      },
      "dev-studio",
    );
    expect(host.querySelectorAll("img")).toHaveLength(1);
  });
});

it("attaches every file type, archives included: agents inspect them with their own tools", async () => {
  mockBackend.pickFiles.mockResolvedValueOnce(["/Users/me/build.zip", "/Users/me/spec.pdf"]);

  function Composer() {
    const [files, setFiles] = useState<string[]>([]);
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
          onSubmit={vi.fn()}
          placeholder="Ask"
          label="Prompt"
          action="Send"
          disabled={false}
          allowDefault
        />
      </QueryClientProvider>
    );
  }

  act(() => {
    root.render(<Composer />);
  });
  click("Attach files");
  await vi.waitFor(() => {
    expect(host.querySelector('[title="/Users/me/build.zip"]')).not.toBeNull();
    expect(host.querySelector('[title="/Users/me/spec.pdf"]')).not.toBeNull();
  });
  expect(host.querySelector('[role="alert"]')).toBeNull();
});
