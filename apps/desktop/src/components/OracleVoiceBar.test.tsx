// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type Mock } from "vitest";

import { openDialog } from "../lib/keyboardTargets";
import { VoiceConversation, type VoiceDependencies } from "../lib/voice/conversation";
import { OracleVoiceBar, OracleVoiceContext, type OracleVoice } from "./OracleVoice";

type DragEvent =
  | { type: "over"; x: number; y: number }
  | { type: "drop"; paths: string[]; x: number; y: number }
  | { type: "leave" };

const { dragListeners, mockBackend } = vi.hoisted(() => {
  const dragListeners: ((event: DragEvent) => void)[] = [];
  return {
    dragListeners,
    mockBackend: {
      dispatch: vi.fn(),
      pickFiles: vi.fn<() => Promise<string[] | null>>(() => Promise.resolve(null)),
      onFileDrag: vi.fn((listener: (event: DragEvent) => void) => {
        dragListeners.push(listener);
        return Promise.resolve(() => {
          const index = dragListeners.indexOf(listener);
          if (index >= 0) dragListeners.splice(index, 1);
        });
      }),
      clipboardFilePaths: vi.fn<() => Promise<string[]>>(() => Promise.resolve([])),
      uploadStreamFile: vi.fn((_streamId: string, path: string) => Promise.resolve(path)),
      attachedImage: vi.fn((path: string) => Promise.resolve(`data:image/png;base64,${path}`)),
      openMicrophoneSettings: vi.fn(),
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

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;
let end: Mock<() => void>;
let attaching: Mock<(work: Promise<unknown>) => void>;
let toggleMute: Mock<() => void>;
let sendFiles: Mock<() => void>;
let setFocused: Mock<(focused: boolean) => void>;

const unused = () => Promise.reject(new Error("unused"));
const deps: VoiceDependencies = {
  listen: unused,
  hear: unused,
  endListening: unused,
  attachVoice: unused,
  detachVoice: unused,
  cancelVoice: unused,
  dispatch: unused,
  startSession: unused,
  hasKey: unused,
  warm: unused,
  prepareAck: unused,
  cancelAck: unused,
  primeChimes: () => undefined,
  chime: () => Promise.resolve(),
};

/** The voice bar while listening, with files kept the way the conversation keeps them. */
function Listening({
  initial = [],
  muted = false,
  focused = true,
}: {
  initial?: string[];
  muted?: boolean;
  focused?: boolean;
}) {
  const [conversation] = useState(() => {
    const created = new VoiceConversation(deps);
    vi.spyOn(created, "toggleMute").mockImplementation(toggleMute);
    vi.spyOn(created, "sendFiles").mockImplementation(sendFiles);
    vi.spyOn(created, "setFocused").mockImplementation(setFocused);
    return created;
  });
  const [files, setFiles] = useState<string[]>(initial);
  const value: OracleVoice = {
    snapshot: {
      phase: "listening",
      problem: null,
      words: "",
      sending: null,
      notice: null,
      files,
      muted,
      focused,
    },
    conversation,
    start: () => undefined,
    end,
    fromHeight: null,
    setSession: () => undefined,
    started: null,
    onAddKey: () => undefined,
    streamId: "dingus",
    setFiles,
    attaching: (work) => {
      attaching(work);
      return work;
    },
  };
  return (
    <QueryClientProvider client={queryClient}>
      <OracleVoiceContext.Provider value={value}>
        {/* Dingus's panel: files dropped anywhere on its content go to the bar. */}
        <div className="oracle-flyout">
          <div className="oracle-flyout-header" />
          <div className="oracle-flyout-content">
            <div className="oracle-flyout-body" />
            <OracleVoiceBar />
          </div>
        </div>
        {/* The rest of the app. */}
        <div className="elsewhere" />
      </OracleVoiceContext.Provider>
    </QueryClientProvider>
  );
}

function render(initial?: string[], muted = false, focused = true) {
  act(() => {
    root.render(
      <Listening {...(initial === undefined ? {} : { initial })} muted={muted} focused={focused} />,
    );
  });
}

function button(label: string): HTMLButtonElement {
  const found = host.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
  if (found === null) throw new Error(`No ${label} button`);
  return found;
}

function paste(target: EventTarget, files: File[], text = "") {
  const clipboardData = new DataTransfer();
  for (const file of files) clipboardData.items.add(file);
  if (text !== "") clipboardData.setData("text/plain", text);
  const event = new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData });
  act(() => {
    target.dispatchEvent(event);
  });
  return event;
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  end = vi.fn<() => void>();
  attaching = vi.fn<(work: Promise<unknown>) => void>();
  toggleMute = vi.fn<() => void>();
  sendFiles = vi.fn<() => void>();
  setFocused = vi.fn<(focused: boolean) => void>();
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

it("puts the attach button just left of End", () => {
  render();
  const buttons = [...host.querySelectorAll(".oracle-voice-bar button")];
  const attach = buttons.indexOf(button("Attach files"));
  expect(attach).toBeGreaterThanOrEqual(0);
  expect(buttons[attach + 1]?.textContent).toBe("End");
});

it("attaches picked files without ending voice, holding listening while it picks", async () => {
  mockBackend.pickFiles.mockResolvedValueOnce(["/Users/me/shot.png", "/Users/me/spec.pdf"]);
  render();
  act(() => {
    button("Attach files").click();
  });
  await vi.waitFor(() => {
    expect(host.querySelector(".session-image img")?.getAttribute("src")).toBe(
      "data:image/png;base64,/Users/me/shot.png",
    );
    expect(host.textContent).toContain("spec.pdf");
  });
  expect(mockBackend.pickFiles).toHaveBeenCalledOnce();
  expect(attaching).toHaveBeenCalledOnce();
  expect(end).not.toHaveBeenCalled();
});

it("removes a file before it's sent", async () => {
  render(["/Users/me/spec.pdf", "/Users/me/notes.txt"]);
  act(() => {
    button("Remove /Users/me/spec.pdf").click();
  });
  await vi.waitFor(() => {
    expect(host.textContent).not.toContain("spec.pdf");
  });
  expect(host.textContent).toContain("notes.txt");
});

it("attaches files pasted while voice is on, and leaves pasted text alone", async () => {
  mockBackend.clipboardFilePaths.mockResolvedValueOnce(["/Users/me/copied.txt"]);
  render();
  const pasted = paste(document.body, [new File(["x"], "copied.txt", { type: "text/plain" })]);
  expect(pasted.defaultPrevented).toBe(true);
  await vi.waitFor(() => {
    expect(host.textContent).toContain("copied.txt");
  });
  expect(attaching).toHaveBeenCalledOnce();

  // Text pasted into a field elsewhere stays there.
  const input = document.createElement("input");
  document.body.append(input);
  const text = paste(input, [], "just words");
  input.remove();
  expect(text.defaultPrevented).toBe(false);
  expect(mockBackend.clipboardFilePaths).toHaveBeenCalledOnce();
});

/** The panel's box, 400 by 600 at the window's corner; the bar is its bottom 50. */
async function panel() {
  await vi.waitFor(() => {
    expect(dragListeners.length).toBeGreaterThan(0);
  });
  const content = host.querySelector(".oracle-flyout-content");
  if (content === null) throw new Error("No panel");
  vi.spyOn(content, "getBoundingClientRect").mockReturnValue({
    left: 0,
    top: 0,
    right: 400,
    bottom: 600,
    width: 400,
    height: 600,
    x: 0,
    y: 0,
    toJSON: () => undefined,
  });
}

function drag(event: DragEvent) {
  act(() => {
    for (const listener of dragListeners) listener(event);
  });
}

function bar(): Element {
  const found = host.querySelector(".oracle-voice-bar");
  if (found === null) throw new Error("No voice bar");
  return found;
}

it("folds the bars into a drop zone for files dragged anywhere over the panel", async () => {
  render();
  await panel();
  // Over the chat, well above the bar.
  drag({ type: "over", x: 200, y: 100 });
  expect(bar().hasAttribute("data-drag")).toBe(true);
  expect(bar().textContent).toContain("Drop to show Dingus");
  // The bars stay underneath, still drawing the live mic.
  expect(bar().querySelector("canvas.oracle-voice-meter")).not.toBeNull();
  // Dragged away, the bars come back.
  drag({ type: "leave" });
  expect(bar().hasAttribute("data-drag")).toBe(false);
  expect(bar().textContent).not.toContain("Drop to show Dingus");
  // Outside the panel, nothing changes.
  drag({ type: "over", x: 500, y: 100 });
  expect(bar().hasAttribute("data-drag")).toBe(false);
});

it("puts dropped files in the tray, to go with what they say next", async () => {
  render();
  await panel();
  drag({ type: "over", x: 200, y: 100 });
  drag({ type: "drop", paths: ["/Users/me/shot.png", "/Users/me/spec.pdf"], x: 200, y: 100 });
  expect(bar().hasAttribute("data-drag")).toBe(false);
  await vi.waitFor(() => {
    expect(bar().querySelector(".oracle-voice-tray .session-image img")?.getAttribute("src")).toBe(
      "data:image/png;base64,/Users/me/shot.png",
    );
  });
  const tray = bar().querySelector(".oracle-voice-tray");
  expect(tray?.textContent).toContain("spec.pdf");
  // A document shows an icon with its name.
  expect(tray?.querySelector(".session-file svg")).not.toBeNull();
  expect(bar().textContent).toContain("Sends with what you say next");
  expect(attaching).toHaveBeenCalledOnce();
  expect(end).not.toHaveBeenCalled();
  expect(toggleMute).not.toHaveBeenCalled();
});

it("takes any file type, archives included, into the tray", async () => {
  mockBackend.pickFiles.mockResolvedValueOnce(["/Users/me/logs.tar.gz"]);
  render();
  await panel();
  drag({ type: "over", x: 200, y: 100 });
  expect(bar().textContent).toContain("Drop to show Dingus");
  drag({ type: "drop", paths: ["/Users/me/build.zip"], x: 200, y: 100 });
  act(() => {
    button("Attach files").click();
  });
  await vi.waitFor(() => {
    const tray = bar().querySelector(".oracle-voice-tray");
    expect(tray?.textContent).toContain("build.zip");
    expect(tray?.textContent).toContain("logs.tar.gz");
  });
  expect(host.querySelector('[role="alert"]')).toBeNull();
});

it("sends the tray now from its arrow, with no words", () => {
  render(["/Users/me/shot.png"]);
  const send = button("Send to Dingus now");
  act(() => {
    send.click();
  });
  expect(sendFiles).toHaveBeenCalledOnce();
});

it("says to send with the arrow while muted", () => {
  render(["/Users/me/shot.png"], true);
  expect(bar().textContent).toContain("Mic muted. Send with the arrow.");
  expect(bar().textContent).not.toContain("Sends with what you say next");
});

it("has no tray, caption, or arrow with nothing attached", () => {
  render();
  expect(bar().querySelector(".oracle-voice-tray")).toBeNull();
  expect(host.querySelector('button[aria-label="Send to Dingus now"]')).toBeNull();
  expect(bar().textContent).not.toContain("Sends with what you say next");
});

it("mutes from the mic icon, named for what it does, with Space in its tooltip", () => {
  render();
  const mic = button("Mute mic");
  expect(mic.title).toBe("Mute mic (Space)");
  expect(mic.getAttribute("aria-pressed")).toBe("false");
  expect(host.querySelector(".oracle-voice-bar")?.hasAttribute("data-muted")).toBe(false);
  act(() => {
    mic.click();
  });
  expect(toggleMute).toHaveBeenCalledOnce();
  expect(end).not.toHaveBeenCalled();
});

it("shows a muted mic as muted, and unmutes from it", () => {
  render([], true);
  const mic = button("Unmute mic");
  expect(mic.title).toBe("Unmute mic (Space)");
  expect(mic.getAttribute("aria-pressed")).toBe("true");
  expect(host.querySelector(".oracle-voice-bar")?.hasAttribute("data-muted")).toBe(true);
  // Slashed through.
  expect(mic.querySelector("svg.oracle-voice-muted-icon")).not.toBeNull();
  act(() => {
    mic.click();
  });
  expect(toggleMute).toHaveBeenCalledOnce();
});

it("says Space mutes while Dingus has focus", () => {
  render();
  expect(button("Mute mic").title).toBe("Mute mic (Space)");
});

it("drops the Space hint without focus, and the mic still toggles", () => {
  render([], false, false);
  const mic = button("Mute mic");
  expect(mic.title).toBe("Mute mic · click Dingus to use Space");
  act(() => {
    mic.click();
  });
  expect(toggleMute).toHaveBeenCalledOnce();
  render([], true, false);
  expect(button("Unmute mic").title).toBe("Unmute mic · click Dingus to use Space");
});

/** Lets the bar's focus wait (for animations to finish) settle. */
async function settle() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

it("moves real focus to the bar once voice starts, so Space works without a click", async () => {
  render();
  await settle();
  expect(document.activeElement).toBe(bar());
  expect(bar().getAttribute("tabindex")).toBe("-1");
  expect(setFocused).toHaveBeenLastCalledWith(true);
});

it("takes focus from the composer it replaced, which is hidden now", async () => {
  const hidden = document.body.appendChild(document.createElement("div"));
  hidden.style.display = "none";
  const composer = hidden.appendChild(document.createElement("textarea"));
  composer.focus();
  render();
  await settle();
  expect(document.activeElement).toBe(bar());
  hidden.remove();
});

it("doesn't take focus from a text field someone is typing in", async () => {
  const field = document.body.appendChild(document.createElement("textarea"));
  field.focus();
  render();
  await settle();
  expect(document.activeElement).toBe(field);
  expect(setFocused).not.toHaveBeenCalledWith(true);
  field.remove();
});

it("follows real focus: away to a composer or terminal, back on a click in the panel", async () => {
  render();
  await settle();
  const elsewhere = host.querySelector(".elsewhere");
  const composer = document.createElement("textarea");
  const terminal = document.createElement("div");
  terminal.className = "xterm";
  const terminalInput = terminal.appendChild(document.createElement("textarea"));
  elsewhere?.append(composer, terminal);
  const click = (target: Element) => {
    act(() => {
      target.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
    });
  };

  // Typing in a composer elsewhere: Space is the composer's.
  act(() => {
    composer.focus();
  });
  expect(setFocused).toHaveBeenLastCalledWith(false);
  // A click on the chat in his panel brings it back to the bar.
  const chat = host.querySelector(".oracle-flyout-body");
  if (chat === null) throw new Error("No chat");
  click(chat);
  expect(document.activeElement).toBe(bar());
  expect(setFocused).toHaveBeenLastCalledWith(true);
  // A terminal elsewhere.
  act(() => {
    terminalInput.focus();
  });
  expect(setFocused).toHaveBeenLastCalledWith(false);
  // Clicking the mic toggles mute and gives the bar focus too.
  click(button("Mute mic"));
  expect(document.activeElement).toBe(bar());
  expect(setFocused).toHaveBeenLastCalledWith(true);
});

it("leaves focus with another control in the panel, and with a text field in it", async () => {
  render();
  await settle();
  const header = host.querySelector(".oracle-flyout-header");
  const control = document.createElement("button");
  const search = document.createElement("input");
  header?.append(control, search);
  for (const target of [control, search]) {
    act(() => {
      target.focus();
      target.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
    });
    expect(document.activeElement).toBe(target);
  }
  expect(setFocused).toHaveBeenLastCalledWith(false);
});

it("rings the focused bar with the app's own focus ring, not one of its own", () => {
  const css = readFileSync(resolve(import.meta.dirname, "../styles.css"), "utf8");
  const rule = (selector: string) => {
    const at = css.indexOf(`${selector} {`);
    if (at < 0) throw new Error(`No ${selector} rule`);
    return css.slice(at, css.indexOf("}", at));
  };
  // The shared ring, as tokens every focus ring uses.
  expect(css.match(/--focus-ring:/g)).toHaveLength(1);
  expect(css.match(/--focus-ring-offset:/g)).toHaveLength(1);
  for (const selector of [":focus-visible", ".oracle-voice-bar:focus"]) {
    expect(rule(selector)).toContain("outline: var(--focus-ring);");
    expect(rule(selector)).toContain("outline-offset: var(--focus-ring-offset);");
  }
  expect(css).not.toContain("oracle-voice-bar[data-focused]");
});

/** The bar after a mic click found no OpenAI key. */
function NoKey({ onAddKey }: { onAddKey: () => void }) {
  const [conversation] = useState(() => {
    const created = new VoiceConversation(deps);
    vi.spyOn(created, "dismiss").mockImplementation(dismiss);
    return created;
  });
  const value: OracleVoice = {
    snapshot: {
      phase: "off",
      problem: { kind: "no_key" },
      words: "",
      sending: null,
      notice: null,
      files: [],
      muted: false,
      focused: false,
    },
    conversation,
    start: () => undefined,
    end,
    fromHeight: null,
    setSession: () => undefined,
    started: null,
    onAddKey,
    streamId: "dingus",
    setFiles: () => undefined,
    attaching: (work) => work,
  };
  return (
    <QueryClientProvider client={queryClient}>
      <OracleVoiceContext.Provider value={value}>
        <OracleVoiceBar />
      </OracleVoiceContext.Provider>
    </QueryClientProvider>
  );
}

const dismiss = vi.fn<() => void>();

function dialogButton(text: string): HTMLButtonElement {
  const found = [...(openDialog()?.querySelectorAll("button") ?? [])].find(
    (candidate) => candidate.textContent.trim() === text,
  );
  if (found === undefined) throw new Error(`No ${text} button in the dialog`);
  return found;
}

it("asks for an OpenAI key in a dialog, and OK takes you to it", () => {
  const onAddKey = vi.fn<() => void>();
  act(() => {
    root.render(<NoKey onAddKey={onAddKey} />);
  });
  const dialog = openDialog();
  expect(dialog?.textContent).toContain("OpenAI");
  expect(dialog?.textContent).toContain("hearing and speaking");
  const ok = dialogButton("OK");
  expect(ok.classList.contains("button-primary")).toBe(true);
  act(() => {
    ok.click();
  });
  expect(dismiss).toHaveBeenCalled();
  expect(onAddKey).toHaveBeenCalledTimes(1);
});

it("closes the key dialog on Cancel without going anywhere", () => {
  const onAddKey = vi.fn<() => void>();
  act(() => {
    root.render(<NoKey onAddKey={onAddKey} />);
  });
  act(() => {
    dialogButton("Cancel").click();
  });
  expect(dismiss).toHaveBeenCalled();
  expect(onAddKey).not.toHaveBeenCalled();
});
