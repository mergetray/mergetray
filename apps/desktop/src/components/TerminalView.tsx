import "@xterm/xterm/css/xterm.css";

import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ITheme } from "@xterm/xterm";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { backend } from "../api";
import { apiErrorOf } from "../api/backend";
import { useDeviceIdentity, useTerminalDevice } from "../api/queries";
import type { ApiError } from "../bindings/ApiError";
import type { DeviceId } from "../bindings/DeviceId";
import type { DeviceIdentity } from "../bindings/DeviceIdentity";
import type { StreamId } from "../bindings/StreamId";
import type { TerminalId } from "../bindings/TerminalId";
import { droppedPathsText } from "../lib/droppedPaths";
import { onTopAt } from "../lib/fileDropTarget";
import { windowOf } from "../lib/realms";
import { ErrorNotice } from "./ErrorNotice";

interface TerminalViewProps {
  terminalId: TerminalId;
  /** Owning stream ID, used to upload dropped/pasted files to a remote host. */
  streamId?: StreamId;
  /** False for an ended session: output only, no input. */
  interactive: boolean;
  /** Explicit remote device override; defaults to the terminal's owning stream device. */
  deviceId?: DeviceId;
  /** Called when the shell ends, with its exit code when it has one. */
  onExit?: (code: number | null) => void;
}

function decodeBase64(data: string): Uint8Array {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
  return bytes;
}

/** ANSI colors tuned for the dark terminal background. */
const PALETTE = {
  black: "#3a3a3e",
  red: "#ff6b6b",
  green: "#4fd18b",
  yellow: "#f5c451",
  blue: "#6aa9ff",
  magenta: "#d59bff",
  cyan: "#5ed8e0",
  white: "#d9d9de",
  brightBlack: "#8e8e95",
  brightRed: "#ff8a8a",
  brightGreen: "#72e3a5",
  brightYellow: "#ffd56b",
  brightBlue: "#8fbfff",
  brightMagenta: "#e3b6ff",
  brightCyan: "#86e8ee",
  brightWhite: "#ffffff",
} satisfies ITheme;

const FONT = {
  family: '"SF Mono", ui-monospace, Menlo, monospace',
  size: 12.5,
  lineHeight: 1.2,
} as const;
/** `.terminal-view`'s padding and border around xterm, from styles.css. */
const FRAME = { x: 12 + 12 + 2, y: 10 + 14 + 2 } as const;
/** Room xterm may keep for its scrollbar. */
const SCROLLBAR = 16;
/**
 * How long the view's size holds before the shell hears of it. A drag resizes
 * the view every frame; the shell redraws once, at the end.
 */
const RESIZE_SHELL_AFTER_MS = 80;

/**
 * The rows and columns a terminal view of this outer size shows, to start its
 * shell at that size. It errs small: zsh pads its first prompt to the width it
 * started at, and a narrower view wraps that padding onto a line of its own.
 */
export function terminalSize(width: number, height: number): { rows: number; cols: number } {
  const context = document.createElement("canvas").getContext("2d");
  let cell = FONT.size * 0.6;
  if (context) {
    context.font = `${String(FONT.size)}px ${FONT.family}`;
    cell = context.measureText("W".repeat(10)).width / 10 || cell;
  }
  return {
    // One column spare, in case xterm rounds its cell wider than the canvas.
    cols: Math.max(20, Math.floor((width - FRAME.x - SCROLLBAR) / cell) - 1),
    rows: Math.max(4, Math.floor((height - FRAME.y) / (FONT.size * FONT.lineHeight))),
  };
}

/** Terminal colors: the CSS tokens for the surface, and the palette above. */
function themeFromCss(): ITheme {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string) => style.getPropertyValue(name).trim();
  return {
    ...PALETTE,
    background: token("--terminal-bg"),
    foreground: token("--terminal-fg"),
    cursor: token("--terminal-fg"),
    selectionBackground: token("--terminal-selection"),
  };
}

/**
 * An xterm.js view of a terminal owned by the Rust core. The shell keeps
 * running when this view unmounts; remounting reattaches and replays scrollback.
 */
export function TerminalView({
  terminalId,
  streamId,
  interactive,
  deviceId,
  onExit,
}: TerminalViewProps) {
  const resolvedDeviceId = useTerminalDevice(terminalId);
  const targetDevice = deviceId ?? resolvedDeviceId;
  const container = useRef<HTMLDivElement>(null);
  const [dropTarget, setDropTarget] = useState(false);
  const [uploadError, setUploadError] = useState<ApiError | null>(null);
  const localDevice = useDeviceIdentity().data;
  // The device whose viewer replaced this one; a terminal has one at a time.
  const [holder, setHolder] = useState<{
    terminalId: TerminalId;
    targetDevice: DeviceId | undefined;
    device: DeviceIdentity;
  } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const activeHolder =
    holder?.terminalId === terminalId && holder.targetDevice === targetDevice
      ? holder.device
      : null;
  const typing = interactive && activeHolder === null;
  // Read when the shell ends, so a new callback doesn't reattach the terminal.
  const exitHandler = useRef(onExit);
  const inputEnabled = useRef(typing);
  const view = useRef<Terminal | null>(null);
  useLayoutEffect(() => {
    exitHandler.current = onExit;
    inputEnabled.current = typing;
    if (view.current) {
      view.current.options.disableStdin = !typing;
      view.current.options.cursorBlink = typing;
    }
  });

  useEffect(() => {
    const element = container.current;
    if (!element) return;
    const terminal = new Terminal({
      fontFamily: FONT.family,
      fontSize: FONT.size,
      lineHeight: FONT.lineHeight,
      cursorBlink: inputEnabled.current,
      disableStdin: !inputEnabled.current,
      scrollback: 10_000,
      theme: themeFromCss(),
      // Brightens any text a program draws too dim to read (WCAG AA).
      minimumContrastRatio: 4.5,
    });
    view.current = terminal;
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(element);
    fit.fit();

    let disposed = false;
    let token: number | null = null;
    let resizeTimer: number | undefined;
    const onEvent = (event: import("../bindings/TerminalEvent").TerminalEvent) => {
      if (disposed) return;
      switch (event.type) {
        case "output":
          terminal.write(decodeBase64(event.data));
          break;
        case "exited": {
          const code = event.code === null ? "" : ` (exit code ${event.code})`;
          terminal.write(`\r\n\x1b[2m[session ended${code}]\x1b[0m\r\n`);
          exitHandler.current?.(event.code);
          break;
        }
        case "taken_over":
          window.clearTimeout(resizeTimer);
          setHolder({
            terminalId,
            targetDevice,
            device: { id: event.deviceId, name: event.deviceName },
          });
          break;
      }
    };
    void (
      targetDevice === undefined
        ? backend.attachTerminal(terminalId, onEvent)
        : backend.attachTerminal(terminalId, onEvent, targetDevice)
    )
      .then((attached) => {
        token = attached;
        if (disposed && attached !== null) {
          void (targetDevice === undefined
            ? backend.detachTerminal(terminalId, attached)
            : backend.detachTerminal(terminalId, attached, targetDevice));
        }
      })
      .catch((error: unknown) => {
        if (!disposed) terminal.write(`\x1b[2m[${apiErrorOf(error).message}]\x1b[0m\r\n`);
      });

    const subscriptions = [
      terminal.onData((data) => {
        if (inputEnabled.current) {
          void (targetDevice === undefined
            ? backend.writeTerminal(terminalId, data)
            : backend.writeTerminal(terminalId, data, targetDevice));
        }
      }),
      terminal.onResize(({ rows, cols }) => {
        if (!inputEnabled.current) return;
        window.clearTimeout(resizeTimer);
        resizeTimer = window.setTimeout(() => {
          void (targetDevice === undefined
            ? backend.resizeTerminal(terminalId, rows, cols)
            : backend.resizeTerminal(terminalId, rows, cols, targetDevice));
        }, RESIZE_SHELL_AFTER_MS);
      }),
    ];
    if (inputEnabled.current) {
      void (targetDevice === undefined
        ? backend.resizeTerminal(terminalId, terminal.rows, terminal.cols)
        : backend.resizeTerminal(terminalId, terminal.rows, terminal.cols, targetDevice));
      terminal.focus();
    }

    // Files dropped on the terminal paste their escaped paths, as Ghostty
    // does. Claude Code attaches a pasted image path as an image. For remote
    // terminals, upload local files to the stream first so the host can read them.
    const resolveDroppedPaths = async (paths: readonly string[]): Promise<string[] | null> => {
      if (targetDevice === undefined || streamId === undefined) return [...paths];
      setUploadError(null);
      const uploaded: string[] = [];
      try {
        for (const path of paths) {
          uploaded.push(await backend.uploadStreamFile(streamId, path, targetDevice));
          if (disposed) return null;
        }
        return uploaded;
      } catch (error) {
        if (!disposed) setUploadError(apiErrorOf(error));
        return null;
      }
    };
    const within = (x: number, y: number) => {
      const box = element.getBoundingClientRect();
      // Not where Dingus's panel floats over the terminal: the drop is his.
      return (
        inputEnabled.current &&
        x >= box.left &&
        x <= box.right &&
        y >= box.top &&
        y <= box.bottom &&
        onTopAt(element, x, y)
      );
    };
    let stopFileDrag: (() => void) | null = null;
    if (inputEnabled.current) {
      void backend
        .onFileDrag((event) => {
          switch (event.type) {
            case "over":
              setDropTarget(within(event.x, event.y));
              break;
            case "drop":
              setDropTarget(false);
              if (event.paths.length > 0 && within(event.x, event.y)) {
                if (targetDevice === undefined || streamId === undefined) {
                  terminal.paste(droppedPathsText(event.paths));
                  terminal.focus();
                } else {
                  void resolveDroppedPaths(event.paths).then((paths) => {
                    if (!disposed && paths !== null && paths.length > 0) {
                      terminal.paste(droppedPathsText(paths));
                      terminal.focus();
                    }
                  });
                }
              }
              break;
            case "leave":
              setDropTarget(false);
              break;
          }
        })
        .then((stop) => {
          if (disposed) stop();
          else stopFileDrag = stop;
        });
    }

    // Pasting files copied in Finder pastes their paths, as Ghostty does.
    // The web view would paste only their names, and Claude Code would then
    // attach the clipboard's image, which is the file's icon. Everything else
    // pastes as xterm would.
    const onPaste = (event: ClipboardEvent) => {
      if (!inputEnabled.current || !event.clipboardData) return;
      event.preventDefault();
      event.stopPropagation();
      const text = event.clipboardData.getData("text/plain");
      void backend
        .clipboardFilePaths()
        .catch(() => [])
        .then(async (paths) => {
          if (disposed) return;
          if (paths.length === 0) {
            terminal.paste(text);
            return;
          }
          const resolved = await resolveDroppedPaths(paths);
          if (resolved !== null && resolved.length > 0) {
            terminal.paste(droppedPathsText(resolved));
          }
        });
    };
    if (inputEnabled.current) element.addEventListener("paste", onPaste, { capture: true });

    let frame = 0;
    const frames = windowOf(element);
    const observer = new frames.ResizeObserver(() => {
      frames.cancelAnimationFrame(frame);
      frame = frames.requestAnimationFrame(() => {
        // Hidden (a closed dock), there's nothing to fit to.
        if (element.clientWidth > 0 && element.clientHeight > 0) fit.fit();
      });
    });
    observer.observe(element);

    return () => {
      disposed = true;
      frames.cancelAnimationFrame(frame);
      window.clearTimeout(resizeTimer);
      observer.disconnect();
      for (const subscription of subscriptions) subscription.dispose();
      stopFileDrag?.();
      element.removeEventListener("paste", onPaste, { capture: true });
      setDropTarget(false);
      setUploadError(null);
      setHolder(null);
      if (token !== null) {
        void (targetDevice === undefined
          ? backend.detachTerminal(terminalId, token)
          : backend.detachTerminal(terminalId, token, targetDevice));
      }
      view.current = null;
      terminal.dispose();
    };
  }, [terminalId, streamId, targetDevice, attempt]);

  // xterm's fit measures its parent's box, padding included, so the padding
  // lives on the outer frame and xterm gets an unpadded host of its own.
  return (
    <div className={dropTarget ? "terminal-view drop-target" : "terminal-view"}>
      {uploadError !== null && (
        <ErrorNotice
          error={uploadError}
          action={{
            label: "Dismiss",
            onClick: () => {
              setUploadError(null);
            },
          }}
        />
      )}
      <div ref={container} className="terminal-host" />
      {activeHolder && (
        <div className="terminal-taken" role="status">
          <p>
            {activeHolder.id === localDevice?.id
              ? "Open in another view"
              : `Open on ${activeHolder.name}`}
          </p>
          <button
            type="button"
            onClick={() => {
              setHolder(null);
              setAttempt((current) => current + 1);
            }}
          >
            Take it back
          </button>
        </div>
      )}
    </div>
  );
}
