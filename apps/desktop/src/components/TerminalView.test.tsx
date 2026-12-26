// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { TerminalEvent } from "../bindings/TerminalEvent";
import { TerminalView } from "./TerminalView";

const { backend, dragListeners, screens } = vi.hoisted(() => {
  const listeners: ((event: TerminalEvent) => void)[] = [];
  const dragListeners: ((
    event:
      | { type: "over"; x: number; y: number }
      | { type: "drop"; paths: string[]; x: number; y: number }
      | { type: "leave" },
  ) => void)[] = [];
  const screens: {
    written: string;
    pasted: string[];
    type: (data: string) => void;
    focus: ReturnType<typeof vi.fn>;
  }[] = [];
  return {
    dragListeners,
    backend: {
      listeners,
      attachTerminal: vi.fn((_id: string, listener: (event: TerminalEvent) => void) => {
        listeners.push(listener);
        return Promise.resolve<number | null>(listeners.length);
      }),
      detachTerminal: vi.fn(() => Promise.resolve()),
      writeTerminal: vi.fn(() => Promise.resolve()),
      resizeTerminal: vi.fn(() => Promise.resolve()),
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
      clipboardFilePaths: vi.fn(() => Promise.resolve<string[]>([])),
      uploadStreamFile: vi.fn((_streamId: string, path: string) =>
        Promise.resolve(`/remote/stream-files/${path.split("/").at(-1) ?? "file"}`),
      ),
      deviceIdentity: vi.fn(() => Promise.resolve({ id: "laptop", name: "Laptop" })),
    },
    screens,
  };
});
vi.mock("../api", () => ({ backend }));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit = vi.fn();
  },
}));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    rows = 24;
    cols = 80;
    options = {};
    written = "";
    pasted: string[] = [];
    type: (data: string) => void = () => undefined;
    loadAddon = vi.fn();
    open = vi.fn();
    focus = vi.fn();
    dispose = vi.fn();
    paste(text: string) {
      this.pasted.push(text);
    }
    constructor() {
      screens.push(this);
    }
    write(data: string | Uint8Array) {
      this.written += typeof data === "string" ? data : new TextDecoder().decode(data);
    }
    onData(listener: (data: string) => void) {
      this.type = listener;
      return { dispose: vi.fn() };
    }
    onResize() {
      return { dispose: vi.fn() };
    }
  },
}));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const update = async (run: () => void) => {
  await act(async () => {
    run();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
};
const send = (event: TerminalEvent) => update(() => backend.listeners.at(-1)?.(event));

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await update(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <TerminalView terminalId="terminal" interactive />
      </QueryClientProvider>,
    );
  });
});
afterEach(async () => {
  await update(() => {
    root.unmount();
  });
  host.remove();
  backend.listeners.length = 0;
  dragListeners.length = 0;
  screens.length = 0;
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

it("says which device has the terminal and takes it back", async () => {
  await send({ type: "taken_over", deviceId: "studio", deviceName: "studio" });
  expect(host.textContent).toContain("Open on studio");

  // Keys typed here no longer reach the shell.
  screens.at(-1)?.type("x");
  expect(backend.writeTerminal).not.toHaveBeenCalled();

  await update(() => host.querySelector("button")?.click());
  expect(backend.attachTerminal).toHaveBeenCalledTimes(2);
  expect(host.textContent).not.toContain("Open on studio");
  await send({ type: "output", data: btoa("back again") });
  expect(screens.at(-1)?.written).toBe("back again");
  screens.at(-1)?.type("y");
  expect(backend.writeTerminal).toHaveBeenCalledWith("terminal", "y");
});

it("doesn't name this device when another view here has the terminal", async () => {
  await send({ type: "taken_over", deviceId: "laptop", deviceName: "Laptop" });
  expect(host.textContent).toContain("Open in another view");
  expect(host.textContent).not.toContain("Laptop");
});

it("shows why a terminal could not be attached", async () => {
  backend.attachTerminal.mockRejectedValueOnce(new Error("studio is offline."));
  await update(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <TerminalView terminalId="other" interactive />
      </QueryClientProvider>,
    );
  });
  expect(screens.at(-1)?.written).toContain("studio is offline.");
});

it("sets up resize, focus, and file drag when switching terminals from a takeover overlay", async () => {
  await send({ type: "taken_over", deviceId: "studio", deviceName: "studio" });
  expect(host.textContent).toContain("Open on studio");

  backend.resizeTerminal.mockClear();
  backend.onFileDrag.mockClear();

  await update(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <TerminalView terminalId="other" interactive />
      </QueryClientProvider>,
    );
  });

  expect(host.textContent).not.toContain("Open on studio");
  expect(backend.resizeTerminal).toHaveBeenCalledWith("other", 24, 80);
  expect(screens.at(-1)?.focus).toHaveBeenCalled();
  expect(backend.onFileDrag).toHaveBeenCalledTimes(1);
});

it("uploads dropped and pasted Finder files before pasting paths into a remote terminal", async () => {
  await update(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <TerminalView
          terminalId="remote-term"
          streamId="stream-remote"
          deviceId="studio"
          interactive
        />
      </QueryClientProvider>,
    );
  });

  const terminalHost = host.querySelector<HTMLDivElement>(".terminal-host");
  expect(terminalHost).not.toBeNull();
  if (terminalHost) {
    vi.spyOn(terminalHost, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 300,
      bottom: 200,
      width: 300,
      height: 200,
      x: 0,
      y: 0,
      toJSON: () => undefined,
    });
  }

  // Drop file on remote terminal.
  await update(() => {
    dragListeners.at(-1)?.({ type: "drop", paths: ["/Users/laptop/shot.png"], x: 50, y: 50 });
  });
  expect(backend.uploadStreamFile).toHaveBeenCalledWith(
    "stream-remote",
    "/Users/laptop/shot.png",
    "studio",
  );
  expect(screens.at(-1)?.pasted).toEqual(["/remote/stream-files/shot.png "]);

  // Paste Finder file into remote terminal.
  backend.clipboardFilePaths.mockResolvedValueOnce(["/Users/laptop/log file.txt"]);
  const clipboardData = new DataTransfer();
  await update(() => {
    terminalHost?.dispatchEvent(
      new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData }),
    );
  });
  expect(backend.uploadStreamFile).toHaveBeenCalledWith(
    "stream-remote",
    "/Users/laptop/log file.txt",
    "studio",
  );
  expect(screens.at(-1)?.pasted.at(-1)).toBe("/remote/stream-files/log\\ file.txt ");
});
