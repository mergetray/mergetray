import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { apiErrorOf, backend } from "../api";
import type { PreviewBounds, PreviewView } from "../api/backend";
import { windowLabelOf } from "../lib/panelWindows";
import { canvasAddress, canvasCursor, canvasLook, canvasPage } from "../lib/previewCanvas";
import { FADE_MS, fadingEdges, overlapsAny, rgbOf } from "../lib/previewBounds";
import { readStored, writeStored } from "../lib/storage";
import { useDispatch, useStreamPreview } from "../api/queries";
import type { SessionId } from "../bindings/SessionId";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { TerminalId } from "../bindings/TerminalId";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import {
  ArrowLeftIcon,
  ArrowRightIcon,
  ChatIcon,
  MonitorIcon,
  PhoneIcon,
  PlayIcon,
  RefreshIcon,
  StopIcon,
  TabletIcon,
  TerminalIcon,
} from "./Icons";
import { SegmentedControl } from "./SegmentedControl";
import { Spinner } from "./Spinner";
import { TextInput } from "./TextInput";
import { ExplodedModule } from "./ExplodedModule";

interface BuildPreviewTabProps {
  detail: StreamDetail;
  /**
   * Where the browser controls go: the stream's tab row, or null while it
   * isn't drawn yet. Without one they sit at the top of the tab.
   */
  toolbar?: HTMLElement | null | undefined;
  onShowOutput: (terminalId: TerminalId) => void;
  onOpenSession: (sessionId: SessionId) => void;
}

/** Browser navigation and this stream's optional start/teardown commands. */
export function BuildPreviewTab({
  detail,
  toolbar,
  onShowOutput,
  onOpenSession,
}: BuildPreviewTabProps) {
  const streamId = detail.summary.stream.id;
  const repository = detail.repository?.repository;
  const configuredUrl = repository?.previewUrl ?? "";
  const preview = useStreamPreview(streamId);
  const dispatch = useDispatch();
  const state = preview.data;
  const owned =
    state?.state === "starting" ||
    state?.state === "running" ||
    state?.state === "cleanup_required";
  const terminalId = state && "terminalId" in state ? state.terminalId : null;
  const detectedUrl = state?.state === "running" ? state.url : "";
  const error = dispatch.isError ? <ErrorNotice error={apiErrorOf(dispatch.error)} /> : null;
  const command = repository?.previewCommand ?? "";
  const phase = state?.state;
  const run = dispatch.mutate;
  const canStart =
    repository !== undefined &&
    phase !== "setting_up" &&
    phase !== "cleanup_required" &&
    !owned &&
    !dispatch.isPending &&
    !preview.isPending;
  // Re-renders when a Start waits on setup, so the empty state says it will start.
  const [, setWaiting] = useState(0);
  /** Starts the preview, first having an agent work out how when it hasn't yet. */
  const start = () => {
    if (command) {
      run({ type: "run_repository_command", streamId, command: "preview", rows: 24, cols: 100 });
      return;
    }
    startAfterSetup.add(streamId);
    setWaiting((count) => count + 1);
    run(
      { type: "set_up_preview", streamId },
      {
        onError: () => {
          startAfterSetup.delete(streamId);
        },
      },
    );
  };
  // Once setup saves a command, start the preview it was asked for.
  useEffect(() => {
    if (!startAfterSetup.has(streamId)) return;
    if (phase === "unavailable") {
      startAfterSetup.delete(streamId);
      return;
    }
    if (phase !== "stopped" || !command) return;
    startAfterSetup.delete(streamId);
    run({ type: "run_repository_command", streamId, command: "preview", rows: 24, cols: 100 });
  }, [streamId, phase, command, run]);
  const willStart = startAfterSetup.has(streamId);
  const startTitle = command
    ? `Start: ${command}`
    : "Start: an agent works out how to run this repository, then it starts";
  const output = terminalId !== null && (
    <IconButton
      variant="outline"
      size="standard"
      label="Show output"
      onClick={() => {
        onShowOutput(terminalId);
      }}
    >
      <TerminalIcon />
    </IconButton>
  );
  const stopping = dispatch.isPending && dispatch.variables.type === "stop_preview";
  const settingUp = phase === "setting_up" || (dispatch.isPending && !owned);
  const teardown = repository?.previewTeardownCommand;
  const controls = (
    <>
      {/* One button that starts the preview or shuts it down. While cleanup is
          needed, the cleanup form below takes over. */}
      {phase !== "cleanup_required" && (
        <Button
          variant="outline"
          className="preview-power"
          title={owned ? (teardown ? `Shutdown: ${teardown}` : "Stop the preview") : startTitle}
          loading={stopping || settingUp}
          disabled={owned ? dispatch.isPending : !canStart}
          iconLeft={owned ? <StopIcon /> : <PlayIcon />}
          onClick={() => {
            if (owned) run({ type: "stop_preview", streamId, teardownCommand: null });
            else start();
          }}
        >
          {/* Both are there, one of them closed, so the width can move between them. */}
          <span className="inline-flex">
            <span className="preview-power-name" aria-hidden={owned}>
              <span>Start</span>
            </span>
            <span className="preview-power-name" aria-hidden={!owned}>
              <span>Shutdown</span>
            </span>
          </span>
        </Button>
      )}
      {phase !== "cleanup_required" && output}
    </>
  );
  const showSession = state?.state === "setting_up" && state.streamId === streamId && (
    <Button
      variant="ghost"
      size="compact"
      iconLeft={<ChatIcon />}
      onClick={() => {
        onOpenSession(state.sessionId);
      }}
    >
      Show session
    </Button>
  );
  const showOutput = terminalId !== null && (
    <Button
      variant="ghost"
      size="compact"
      iconLeft={<TerminalIcon />}
      onClick={() => {
        onShowOutput(terminalId);
      }}
    >
      Show output
    </Button>
  );
  const bigStart = (busy: boolean, label: string) => (
    <button
      type="button"
      className="preview-start"
      aria-label={label}
      title={busy ? undefined : startTitle}
      disabled={busy || !canStart}
      onClick={start}
    >
      {busy ? <Spinner label={label} /> : <PlayIcon />}
    </button>
  );
  let empty: ReactNode = null;
  switch (state?.state) {
    case undefined:
      empty = <PreviewEmpty action={<Spinner label="Loading the preview" />} />;
      break;
    case "not_configured":
    case "stopped":
    case "unavailable":
      if (!repository) {
        empty = (
          <PreviewEmptyArt title="Nothing to run here">
            This stream has no repository. Enter an address above to open a page.
          </PreviewEmptyArt>
        );
        break;
      }
      empty = (
        <PreviewEmptyArt
          title={phase === "unavailable" ? "No web preview yet" : "No preview yet"}
          action={
            <Button
              variant="outline"
              size="large"
              loading={dispatch.isPending}
              disabled={dispatch.isPending || !canStart}
              title={startTitle}
              iconLeft={<PlayIcon />}
              onClick={start}
            >
              Start the preview
            </Button>
          }
        >
          {phase === "unavailable" && state.reason}
        </PreviewEmptyArt>
      );
      break;
    case "setting_up":
      empty = (
        <PreviewEmpty
          action={bigStart(true, "Working out how to run it")}
          title="Working out how to run it"
          hint={showSession}
        >
          An agent is finding this repository's dev server command.{" "}
          {willStart ? "The preview starts as soon as it's done." : "Start it when it's done."}
        </PreviewEmpty>
      );
      break;
    case "starting":
      empty = (
        <PreviewEmpty
          action={bigStart(true, "Starting the preview")}
          title="Starting the preview"
          hint={showOutput}
        >
          Waiting for the dev server to print its address.
        </PreviewEmpty>
      );
      break;
    case "running":
      empty = <PreviewEmpty title="The preview is running" />;
      break;
    case "cleanup_required":
      break;
  }
  // Shown above a page; without one, the empty state says the same.
  let status: ReactNode = null;
  switch (state?.state) {
    case "starting":
      status = <p className="text-sm text-[var(--text-muted)]">Starting the preview…</p>;
      break;
    case "setting_up":
      status = (
        <p className="text-sm text-[var(--text-muted)]">Working out how to run this repository…</p>
      );
      break;
    case "unavailable":
      status = <p className="text-sm text-[var(--text-muted)]">{state.reason}</p>;
      break;
    case undefined:
    case "not_configured":
    case "stopped":
    case "running":
    case "cleanup_required":
      break;
  }
  const notice = (
    <>
      {state?.state === "cleanup_required" && (
        <PreviewCleanup
          command={state.teardownCommand}
          detail={state.detail}
          output={output}
          error={error}
          pending={dispatch.isPending}
          onStop={(teardown) => {
            run({ type: "stop_preview", streamId, teardownCommand: teardown });
          }}
        />
      )}
      {phase !== "cleanup_required" && error}
      {preview.isError && <ErrorNotice error={apiErrorOf(preview.error)} />}
    </>
  );
  return (
    <PreviewBrowser
      streamId={streamId}
      toolbar={toolbar}
      stopped={owned ? false : phase === "stopped" ? true : undefined}
      url={configuredUrl === "" ? detectedUrl : configuredUrl}
      detectedUrl={detectedUrl}
      controls={controls}
      status={status}
      notice={notice}
      empty={empty}
    />
  );
}

/** Streams whose Start asked setup to find the commands, so it starts once they're saved. */
const startAfterSetup = new Set<string>();

/** Nothing open and nothing started: the module fills the tab, with the action under it. The title is for screen readers only. */
function PreviewEmptyArt({
  title,
  action,
  children,
}: {
  title: string;
  action?: ReactNode;
  /** A line under the action, for a real reason only. */
  children?: ReactNode;
}) {
  return (
    <div className="preview-empty preview-empty-art">
      <strong className="sr-only">{title}</strong>
      <ExplodedModule variant="build" fill>
        {action}
        {children && <p>{children}</p>}
      </ExplodedModule>
    </div>
  );
}

/** The tab's centered call to action while no page is open. */
function PreviewEmpty({
  action,
  title,
  hint,
  children,
}: {
  action?: ReactNode;
  title?: string;
  hint?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="preview-empty">
      {action}
      {title && <strong>{title}</strong>}
      {children && <p>{children}</p>}
      {hint && <div className="preview-empty-hint">{hint}</div>}
    </div>
  );
}

function PreviewCleanup({
  command,
  detail,
  output,
  error,
  pending,
  onStop,
}: {
  command: string;
  detail: string;
  output: ReactNode;
  error: ReactNode;
  pending: boolean;
  onStop: (command: string) => void;
}) {
  const [teardown, setTeardown] = useState(command);
  return (
    <div className="flex flex-col gap-2 p-3">
      <strong>Preview resources</strong>
      <p>{detail}</p>
      <form
        className="flex w-full max-w-xl flex-col gap-2 pt-2"
        onSubmit={(event) => {
          event.preventDefault();
          onStop(teardown);
        }}
      >
        <TextInput
          label="Preview teardown command"
          value={teardown}
          onChange={setTeardown}
          mono
          noAutoCorrect
        />
        <p>Correct this stream's teardown command if needed, then retry.</p>
        <div className="flex justify-center gap-2">
          <Button
            type="submit"
            title={teardown || "Stop the preview process"}
            variant="outline"
            size="standard"
            iconLeft={<StopIcon />}
            loading={pending}
            disabled={pending}
          >
            Teardown
          </Button>
          {output}
        </div>
        {error}
      </form>
    </div>
  );
}

interface PreviewBrowserProps {
  streamId: string;
  toolbar: HTMLElement | null | undefined;
  stopped: boolean | undefined;
  url: string;
  detectedUrl: string;
  controls: ReactNode;
  /** Shown above a page while one is open. */
  status: ReactNode;
  /** Shown above the page or the empty state. */
  notice: ReactNode;
  /** Shown while no page is open. */
  empty: ReactNode;
}

/** Viewport sizes the page can be shown at; desktop fills the tab. */
/** The sizes the browser preview shows a page at. The canvas has its own. */
type PreviewDevice = "desktop" | "tablet" | "mobile";
const devices = {
  desktop: null,
  tablet: { width: 768, height: 1024 },
  mobile: { width: 390, height: 844 },
} as const satisfies Record<PreviewDevice, { width: number; height: number } | null>;
const deviceOptions = [
  { value: "desktop", label: "Desktop", icon: <MonitorIcon /> },
  { value: "tablet", label: "Tablet", icon: <TabletIcon /> },
  { value: "mobile", label: "Mobile", icon: <PhoneIcon /> },
] satisfies { value: PreviewDevice; label: string; icon: ReactNode }[];

/** A browser whose address is independent of the environment lifecycle. */
function PreviewBrowser({
  streamId,
  toolbar,
  stopped,
  url,
  detectedUrl,
  controls,
  status,
  notice,
  empty,
}: PreviewBrowserProps) {
  const storageKey = `mergetray.preview-url.${streamId}`;
  // An address the person chose for this stream. Teardown forgets it by
  // saving "", which counts as none, so the running preview's own address opens.
  const [remembered] = useState(() => {
    const saved = readStored(storageKey);
    return saved === "" ? null : saved;
  });
  const [manual, setManual] = useState(Boolean(remembered));
  const initial = remembered ?? url;
  const [source, setSource] = useState(url);
  const frame = useRef<HTMLIFrameElement>(null);
  const [address, setAddress] = useState(initial);
  const [current, setCurrent] = useState(initial);
  // How the canvas was left in this stream, kept here because the canvas's own
  // address, and so its storage, is new each time the app starts.
  const lookKey = `mergetray.preview-look.${streamId}`;
  const [look, setLook] = useState(() => readStored(lookKey) ?? "");
  // `look` is how it opens; the canvas takes it from there.
  const [page, setPage] = useState({ src: initial, load: 0, look });
  const [refused, setRefused] = useState(false);
  const [device, setDevice] = useState<PreviewDevice>("desktop");
  const view = backend.previewView;
  // The native view shows the page on the canvas, once its port is known.
  const [canvas, setCanvas] = useState<number | null>(null);
  const [canvasError, setCanvasError] = useState<unknown>(null);
  useEffect(() => {
    view?.canvasPort().then(setCanvas, setCanvasError);
  }, [view]);
  // The canvas fills the tab and sizes the page itself.
  const size = view ? null : devices[device];
  const frameStyle = size === null ? undefined : { width: size.width, maxHeight: size.height };
  const [wasStopped, setWasStopped] = useState(stopped);
  if (stopped !== wasStopped) {
    setWasStopped(stopped);
    if (stopped && wasStopped === false) {
      setManual(false);
      setSource("");
      setPage({ src: "", load: page.load + 1, look });
      setCurrent("");
      setAddress("");
      writeStored(storageKey, "");
    }
  }
  if (!stopped && url && url !== source) {
    setSource(url);
    if (!manual) {
      setAddress(url);
      setCurrent(url);
      setPage({ src: url, load: page.load + 1, look });
    }
  }
  // A running preview's own address opens by itself, once per address, unless
  // a configured URL takes precedence or the person chose an address for this
  // stream. Moving to another site afterwards sticks.
  const [autoOpened, setAutoOpened] = useState("");
  const detected = parsed(detectedUrl);
  if (
    detected &&
    !manual &&
    url === detectedUrl &&
    detectedUrl !== autoOpened &&
    detected.origin !== parsed(current)?.origin
  ) {
    setAutoOpened(detectedUrl);
    setManual(false);
    writeStored(storageKey, "");
    setAddress(detected.href);
    setCurrent(detected.href);
    setPage({ src: detected.href, load: page.load + 1, look });
  }
  const open = (next: URL) => {
    setManual(true);
    writeStored(storageKey, next.href);
    setRefused(false);
    setAddress(next.href);
    setCurrent(next.href);
    setPage({ src: next.href, load: page.load + 1, look });
  };
  const command = (action: "read" | "reload" | "back" | "forward") => {
    if (view) {
      // The native view reports its own address; there is nothing to read.
      if (action !== "read") inOrder(() => view.go(action));
      return;
    }
    const origin = parsed(current)?.origin;
    if (origin)
      frame.current?.contentWindow?.postMessage(
        { type: `mergetray-preview-${action}` },
        origin === "null" ? "*" : origin,
      );
  };
  useEffect(() => {
    const receive = (event: MessageEvent<unknown>) => {
      const data = event.data;
      if (
        event.source !== frame.current?.contentWindow ||
        typeof data !== "object" ||
        data === null ||
        !("type" in data) ||
        data.type !== "mergetray-preview-location" ||
        !("url" in data) ||
        typeof data.url !== "string"
      )
        return;
      const next = parsed(data.url);
      if (
        next?.origin !== event.origin ||
        (!webAddress(next) && !(backend.kind === "mock" && next.protocol === "data:"))
      )
        return;
      setCurrent(next.href);
      setAddress(next.href);
    };
    window.addEventListener("message", receive);
    return () => {
      window.removeEventListener("message", receive);
    };
  }, []);
  const controlsForm = (
    <form
      className="design-toolbar"
      onSubmit={(event) => {
        event.preventDefault();
        const next = parsed(address, current || undefined);
        if (!next || !webAddress(next)) {
          setRefused(true);
          return;
        }
        setRefused(false);
        setAddress(next.href);
        if (next.href === current) {
          command("reload");
        } else {
          open(next);
        }
      }}
    >
      <IconButton
        variant="ghost"
        size="standard"
        label="Back"
        onClick={() => {
          command("back");
        }}
      >
        <ArrowLeftIcon />
      </IconButton>
      <IconButton
        variant="ghost"
        size="standard"
        label="Forward"
        onClick={() => {
          command("forward");
        }}
      >
        <ArrowRightIcon />
      </IconButton>
      <IconButton
        type="submit"
        variant="ghost"
        size="standard"
        label="Reload"
        title="Reload, or go to the address"
      >
        <RefreshIcon />
      </IconButton>
      <TextInput
        label="Address"
        placeholder="https://..."
        size="standard"
        value={address}
        onChange={(value) => {
          setAddress(value);
          setRefused(false);
        }}
        invalid={refused}
        mono
        noAutoCorrect
        className="design-address flex-1"
      />
      {/* The canvas has the sizes in its own bar. */}
      {!view && (
        <SegmentedControl
          value={device}
          onChange={setDevice}
          options={deviceOptions}
          label="Device"
          size="standard"
          iconOnly
          className="flex-none"
        />
      )}
      <div className="flex flex-none items-center gap-2 pl-2">
        {controls}
        {/* With a configured or chosen URL, the detected one opens only when asked. */}
        {detectedUrl &&
          (manual || url !== detectedUrl) &&
          parsed(detectedUrl)?.origin !== parsed(current)?.origin && (
            <Button
              variant="ghost"
              size="standard"
              onClick={() => {
                const next = parsed(detectedUrl);
                if (next) open(next);
              }}
            >
              Open detected URL
            </Button>
          )}
      </div>
    </form>
  );
  return (
    <div className="design-tab">
      {toolbar === undefined ? controlsForm : toolbar && createPortal(controlsForm, toolbar)}
      {refused && <p className="design-refused">Enter an http:// or https:// address.</p>}
      {notice}
      {canvasError !== null && <ErrorNotice error={apiErrorOf(canvasError)} />}
      {page.src && status}
      <div className="design-stage">
        {page.src && view ? (
          <NativePage
            view={view}
            src={canvas === null ? null : canvasAddress(canvas, page.src, page.look, streamId)}
            load={page.load}
            style={frameStyle}
            onLocation={(url) => {
              // The address is still the page's own, and the next page opens
              // looking the way this one does.
              if (canvas === null) return;
              const left = canvasLook(url, canvas);
              if (left !== null && left !== look) {
                setLook(left);
                writeStored(lookKey, left);
              }
              const next = parsed(canvasPage(url, canvas) ?? url);
              if (!next || !webAddress(next)) return;
              setCurrent(next.href);
              setAddress(next.href);
            }}
          />
        ) : page.src ? (
          <iframe
            ref={frame}
            key={page.load}
            className="design-frame"
            title="Preview"
            src={page.src}
            onLoad={() => {
              command("read");
            }}
            sandbox="allow-scripts allow-same-origin allow-forms allow-modals allow-popups allow-downloads"
            style={frameStyle}
          />
        ) : (
          empty
        )}
      </div>
    </div>
  );
}

/**
 * Calls to the native view, one at a time and in order, across every tab
 * that uses it: a stream's page can close only after it opened, and the next
 * stream's page opens only after that close.
 */
let viewCalls = Promise.resolve();
function inOrder(call: () => Promise<void>, onError?: (error: unknown) => void) {
  viewCalls = viewCalls.then(call).catch((error: unknown) => {
    if (onError) onError(error);
    // Moving, hiding and closing are best effort; the address bar and controls still work.
    else console.warn("Preview view:", error);
  });
}

interface NativePageProps {
  view: PreviewView;
  /** Null until the canvas is ready to show the page. */
  src: string | null;
  /** Changes to open `src` again, reloading it. */
  load: number;
  style: CSSProperties | undefined;
  onLocation: (url: string) => void;
}

/**
 * Keeps the native view's place in the layout. The view is drawn above the
 * interface, so it follows this box as the layout moves, and hides while
 * anything else (a menu, a dialog, Dingus) is drawn over the box. Under Dingus
 * or a dialog it fades out to the box's theme colour first, and fades back in
 * once it shows again.
 */
function NativePage({ view, src, load, style, onLocation }: NativePageProps) {
  const slot = useRef<HTMLDivElement>(null);
  const placed = useRef("");
  // Whether the page is under its veil, faded out to the theme colour.
  const veiled = useRef(false);
  const located = useRef(onLocation);
  // Why opening this page failed; kept with the attempt so a new one clears it.
  const [failed, setFailed] = useState<{ attempt: string; error: unknown } | null>(null);
  // The pointer the canvas shows. This box is under it and gets the same mouse
  // moves, so it shows the same one; otherwise the pointer flickers.
  const [pointer, setPointer] = useState<{ attempt: string; cursor: string } | null>(null);
  const attempt = `${String(load)} ${src ?? ""}`;
  useEffect(() => {
    located.current = onLocation;
  });
  useEffect(() => {
    if (src === null) return;
    const bounds = slot.current ? placement(slot.current).bounds : null;
    placed.current = JSON.stringify(bounds);
    inOrder(
      () => view.open(src, bounds),
      (error) => {
        setFailed({ attempt: `${String(load)} ${src}`, error });
      },
    );
  }, [view, src, load]);
  useEffect(() => {
    let stopped = false;
    let stop: (() => void) | undefined;
    view
      .onCursor((cursor) => {
        setPointer({ attempt, cursor: canvasCursor(cursor) });
      })
      .then(
        (unlisten) => {
          if (stopped) unlisten();
          else stop = unlisten;
        },
        (error: unknown) => {
          console.warn("Preview view:", error);
        },
      );
    return () => {
      stopped = true;
      stop?.();
    };
  }, [view, attempt]);
  const cursor = pointer?.attempt === attempt ? pointer.cursor : undefined;
  useEffect(() => {
    // The window and page the slot is in: an undocked panel's are its own.
    // A window covered by another, as the main window can be by an undocked
    // panel, stops getting frames.
    const doc = slot.current?.ownerDocument ?? document;
    const frames = doc.defaultView ?? window;
    let frame = 0;
    const syncBounds = () => {
      frame = 0;
      const { bounds, fade } = slot.current ? placement(slot.current) : HIDDEN;
      const key = JSON.stringify(bounds);
      if (key === placed.current) return;
      placed.current = key;
      const color =
        fade && slot.current ? rgbOf(frames.getComputedStyle(slot.current).backgroundColor) : null;
      if (bounds === null && color !== null) {
        veiled.current = true;
        inOrder(async () => {
          await view.veil(color);
          await new Promise((done) => frames.setTimeout(done, FADE_MS));
          await view.place(null);
        });
        return;
      }
      inOrder(() => view.place(bounds));
      if (bounds !== null && veiled.current) {
        veiled.current = false;
        inOrder(() => view.veil(null));
      }
    };
    const schedule = () => {
      if (frame === 0) frame = frames.requestAnimationFrame(syncBounds);
    };
    schedule();
    const resize = new frames.ResizeObserver(schedule);
    if (slot.current) {
      resize.observe(slot.current);
      if (slot.current.parentElement) resize.observe(slot.current.parentElement);
    }
    resize.observe(doc.documentElement);
    const mutations = new frames.MutationObserver(schedule);
    mutations.observe(doc.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["style", "class", "open", "hidden", "aria-hidden", "data-state"],
    });
    frames.addEventListener("resize", schedule);
    doc.addEventListener("scroll", schedule, true);
    doc.addEventListener("toggle", schedule, true);
    doc.addEventListener("transitionend", schedule, true);
    doc.addEventListener("animationend", schedule, true);
    doc.addEventListener("visibilitychange", schedule);
    let last = "";
    const poll = setInterval(() => {
      if (doc.hidden) return;
      // Covers in-page routes too, which fire no load events.
      view.url().then(
        (url) => {
          if (url === null || url === last) return;
          last = url;
          located.current(url);
        },
        () => undefined,
      );
    }, 500);
    return () => {
      frames.cancelAnimationFrame(frame);
      resize.disconnect();
      mutations.disconnect();
      frames.removeEventListener("resize", schedule);
      doc.removeEventListener("scroll", schedule, true);
      doc.removeEventListener("toggle", schedule, true);
      doc.removeEventListener("transitionend", schedule, true);
      doc.removeEventListener("animationend", schedule, true);
      doc.removeEventListener("visibilitychange", schedule);
      clearInterval(poll);
      // Keep how the canvas was left, which the poll may not have seen yet.
      const leaving = located.current;
      inOrder(async () => {
        const url = await view.url().catch(() => null);
        if (url !== null && url !== last) leaving(url);
        await view.close();
      });
    };
  }, [view]);
  return (
    <div ref={slot} className="design-frame design-frame-native" style={{ ...style, cursor }}>
      {failed?.attempt === attempt && <ErrorNotice error={apiErrorOf(failed.error)} />}
    </div>
  );
}

interface Placement {
  /** Where to draw the view, or `null` to hide it. */
  bounds: PreviewBounds | null;
  /** Whether to fade the page out before hiding it: Dingus or a dialog covers it. */
  fade: boolean;
}

const HIDDEN: Placement = { bounds: null, fade: false };

/**
 * Where the native view can be drawn over `slot`: the part of it inside the
 * stage, or `null` bounds when none of it shows or something covers it.
 * `[data-preview-fade]` overlays (Dingus, a dialog's backdrop) are checked
 * first, so the page fades under them. Then points across the box are
 * hit-tested, since an overlay there would sit under the view, and open
 * popovers (menus, pickers) are checked whole, since a small one can fall
 * between those points.
 */
function placement(slot: HTMLElement): Placement {
  // In an undocked panel's window, the slot is in that window's document.
  const document = slot.ownerDocument;
  const box = slot.getBoundingClientRect();
  const stage = slot.parentElement?.getBoundingClientRect() ?? box;
  const left = Math.round(Math.max(box.left, stage.left));
  const top = Math.round(Math.max(box.top, stage.top));
  const width = Math.round(Math.min(box.right, stage.right)) - left;
  const height = Math.round(Math.min(box.bottom, stage.bottom)) - top;
  if (width < 1 || height < 1) return HIDDEN;
  if (overlapsAny({ left, top, width, height }, fadingEdges(document)))
    return { bounds: null, fade: true };
  for (const popover of document.querySelectorAll(":popover-open")) {
    const over = popover.getBoundingClientRect();
    if (
      over.left < left + width &&
      over.right > left &&
      over.top < top + height &&
      over.bottom > top
    )
      return HIDDEN;
  }
  for (const fx of [0.02, 0.5, 0.98])
    for (const fy of [0.02, 0.5, 0.98])
      if (document.elementFromPoint(left + width * fx, top + height * fy) !== slot) return HIDDEN;
  const viewportHeight = document.defaultView?.innerHeight ?? document.documentElement.clientHeight;
  return {
    bounds: { window: windowLabelOf(document), x: left, y: top, width, height, viewportHeight },
    fade: false,
  };
}

function webAddress(url: URL): boolean {
  return url.protocol === "http:" || url.protocol === "https:";
}

/** `text` as an address, relative to `base` when it's a path. */
function parsed(text: string, base?: string): URL | null {
  try {
    return new URL(text.trim(), base);
  } catch {
    return null;
  }
}
