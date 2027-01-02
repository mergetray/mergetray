import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { apiErrorOf, backend } from "../api";
import type { PreviewBounds, PreviewView } from "../api/backend";
import { windowLabelOf } from "../lib/panelWindows";
import {
  canvasAddress,
  canvasCursor,
  canvasLook,
  canvasPage,
  resumedPage,
} from "../lib/previewCanvas";
import { FADE_MS, fadingEdges, overlapsAny, rgbOf } from "../lib/previewBounds";
import { readStored, writeStored } from "../lib/storage";
import {
  useDispatch,
  useSessionDetail,
  useStreamDeviceContext,
  useStreamPreviews,
} from "../api/queries";
import { previewSetupProposal } from "../lib/previewSetupProposal";
import { rememberedAddressKey, selectedServer } from "../lib/servers";
import type { ServerId } from "../bindings/ServerId";
import type { ServerPreview } from "../bindings/ServerPreview";
import type { ServerState } from "../bindings/ServerState";
import type { SessionId } from "../bindings/SessionId";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { TerminalId } from "../bindings/TerminalId";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { Menu } from "./Menu";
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
import { Notice } from "./Notice";
import { PendingApprovals } from "./SessionView";
import { PreviewSetupDialog } from "./PreviewSetupDialog";
import { usePanelVisible } from "../lib/panelVisibility";
import { SimulatorPreview } from "./SimulatorPreview";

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

/** Browser navigation and this stream's servers, each with its own start and teardown. */
export function BuildPreviewTab(props: BuildPreviewTabProps) {
  const remoteDeviceId = useStreamDeviceContext();
  if (remoteDeviceId !== undefined) {
    const host = props.detail.summary.deviceName.trim() || "the remote computer";
    return (
      <div className="design-tab">
        <div className="design-stage">
          <PreviewEmpty title="Previews aren’t available for remote streams yet">
            Web previews (localhost) and iOS Simulator previews run on {host} and can’t be viewed
            from this Mac yet.
          </PreviewEmpty>
        </div>
      </div>
    );
  }
  return <LocalBuildPreviewTab {...props} />;
}

function LocalBuildPreviewTab({
  detail,
  toolbar,
  onShowOutput,
  onOpenSession,
}: BuildPreviewTabProps) {
  const streamId = detail.summary.stream.id;
  const repository = detail.repository?.repository;
  const previews = useStreamPreviews(streamId);
  const dispatch = useDispatch();
  const setup = previews.data?.setup;
  const servers = previews.data?.servers ?? [];
  const selectionKey = `mergetray.preview-server.${streamId}`;
  const [chosen, setChosen] = useState(() => readStored(selectionKey));
  const selected = selectedServer(servers, chosen);
  const choose = (serverId: ServerId) => {
    setChosen(serverId);
    writeStored(selectionKey, serverId);
  };
  const state = selected?.state;
  const owned =
    state?.state === "starting" ||
    state?.state === "running" ||
    state?.state === "cleanup_required";
  const terminalId = state?.terminalId ?? null;
  const target = state?.state === "running" ? state.target : null;
  const detectedUrl = target?.kind === "url" ? target.url : "";
  const configuredUrl = selected?.server.url ?? "";
  const error = dispatch.isError ? <ErrorNotice error={apiErrorOf(dispatch.error)} /> : null;
  const command = selected?.server.command ?? "";
  const settingUpNow = setup?.state === "setting_up";
  const run = dispatch.mutate;
  const canStart =
    repository !== undefined &&
    !settingUpNow &&
    state?.state !== "cleanup_required" &&
    !owned &&
    !dispatch.isPending &&
    !previews.isPending;
  // Re-renders when a Start waits on setup, so the empty state says it will start.
  const [, setWaiting] = useState(0);
  const startServer = (serverId: ServerId) => {
    choose(serverId);
    run({ type: "start_preview", streamId, serverId, rows: 24, cols: 100 });
  };
  /** Starts the selected server, first having an agent work out the servers when there are none. */
  const start = () => {
    if (selected && !selected.archived) {
      startServer(selected.server.id);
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
  // Once setup saves its servers, start the only one; with several, the person picks.
  const only = servers.length === 1 ? servers[0] : undefined;
  useEffect(() => {
    if (!startAfterSetup.has(streamId) || setup === undefined) return;
    if (setup.state === "setting_up" || setup.state === "not_configured") return;
    startAfterSetup.delete(streamId);
    if (setup.state === "ready" && only?.state.state === "stopped")
      run({ type: "start_preview", streamId, serverId: only.server.id, rows: 24, cols: 100 });
  }, [streamId, setup, only, run]);
  const willStart = startAfterSetup.has(streamId);
  const startTitle = command
    ? `Start: ${command}`
    : "Start: an agent works out what this repository can run, then it starts";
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
  const settingUp = settingUpNow || (dispatch.isPending && !owned);
  const teardown = selected?.server.teardownCommand;
  const stop = (serverId: ServerId, teardownCommand: string | null) => {
    run({ type: "stop_preview", streamId, serverId, teardownCommand });
  };
  const switcher = servers.length > 1 && selected && (
    <Menu
      label={
        <span className="server-switch">
          <ServerDot state={selected.state} />
          {selected.server.name}
        </span>
      }
      title="Switch server"
      size="standard"
      items={servers.map((preview) => ({
        label: preview.server.name,
        description: serverStatus(preview),
        onSelect: () => {
          choose(preview.server.id);
        },
      }))}
    />
  );
  const controls = (
    <>
      {/* One button that starts the selected server or shuts it down. While
          cleanup is needed, the cleanup form below takes over. */}
      {state?.state !== "cleanup_required" && (
        <Button
          variant="outline"
          className="preview-power"
          title={owned ? (teardown ? `Shutdown: ${teardown}` : "Stop the server") : startTitle}
          loading={stopping || settingUp}
          disabled={owned ? dispatch.isPending : !canStart}
          iconLeft={owned ? <StopIcon /> : <PlayIcon />}
          onClick={() => {
            if (owned && selected) stop(selected.server.id, null);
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
      {state?.state !== "cleanup_required" && output}
    </>
  );
  // The agent working out the servers, first time or again; its own stream links to it.
  const setupSession =
    setup?.state === "setting_up" ? setup : setup?.state === "ready" ? setup.rediscovering : null;
  const showSession = setupSession?.streamId === streamId && (
    <Button
      variant="ghost"
      size="compact"
      iconLeft={<ChatIcon />}
      onClick={() => {
        onOpenSession(setupSession.sessionId);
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
  let empty: ReactNode;
  if (previews.data === undefined) {
    // Loading the servers failed; the notice says why, and an address still opens.
    empty = null;
  } else if (!repository) {
    empty = (
      <PreviewEmptyArt title="Nothing to run here">
        This stream has no repository. Enter an address above to open a page.
      </PreviewEmptyArt>
    );
  } else if (state?.state === "starting") {
    empty = (
      <PreviewStage>
        <PreviewEmptyContent
          action={bigStart(true, `Starting ${selected?.server.name ?? "the server"}`)}
          title={`Starting ${selected?.server.name ?? "the server"}`}
          hint={showOutput}
        >
          Waiting for the server to print its address or simulator.
        </PreviewEmptyContent>
      </PreviewStage>
    );
  } else if (state?.state === "running") {
    empty = (
      <PreviewStage>
        <PreviewEmptyContent title={`${selected?.server.name ?? "The server"} is running`} />
      </PreviewStage>
    );
  } else if (state?.state === "cleanup_required") {
    empty = null;
  } else if (setup?.state === "setting_up") {
    empty = (
      <PreviewStage>
        <PreviewEmptyContent
          action={bigStart(true, "Working out what can run")}
          title="Working out what can run"
          hint={showSession}
        >
          An agent is finding this repository's dev servers.{" "}
          {willStart
            ? "If it finds one server, it starts as soon as it's done."
            : "Start one when it's done."}
        </PreviewEmptyContent>
      </PreviewStage>
    );
  } else if (servers.length > 0) {
    empty = (
      <PreviewStage>
        <ServerTable
          servers={servers}
          selectedId={selected?.server.id}
          busy={dispatch.isPending}
          onSelect={choose}
          onStart={startServer}
          onStop={(serverId) => {
            stop(serverId, null);
          }}
          footer={
            showSession && (
              <>
                <p>
                  An agent is working out this repository's servers again. These still run until you
                  approve what it finds.
                </p>
                <div className="preview-empty-hint">{showSession}</div>
              </>
            )
          }
        />
      </PreviewStage>
    );
  } else {
    empty = (
      <PreviewEmptyArt
        title={setup?.state === "unavailable" ? "No web preview yet" : "No preview yet"}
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
        {setup?.state === "unavailable" && setup.reason}
      </PreviewEmptyArt>
    );
  }
  // Shown above a page; without one, the empty state says the same.
  let status: ReactNode = null;
  if (state?.state === "starting") {
    status = <p className="text-sm text-[var(--text-muted)]">Starting the server…</p>;
  } else if (setup?.state === "setting_up") {
    status = (
      <p className="text-sm text-[var(--text-muted)]">Working out what this repository can run…</p>
    );
  } else if (setup?.state === "unavailable") {
    status = <p className="text-sm text-[var(--text-muted)]">{setup.reason}</p>;
  }
  const notice = (
    <>
      {setupSession && <SetupApprovals sessionId={setupSession.sessionId} />}
      {state?.state === "cleanup_required" && selected && (
        <PreviewCleanup
          key={selected.server.id}
          name={selected.server.name}
          command={state.teardownCommand}
          detail={state.detail}
          output={output}
          error={error}
          pending={dispatch.isPending}
          onStop={(command) => {
            stop(selected.server.id, command);
          }}
        />
      )}
      {state?.state !== "cleanup_required" && error}
      {previews.isError && <ErrorNotice error={apiErrorOf(previews.error)} />}
    </>
  );
  // Until the servers are known, which one's page to open isn't; opening
  // another and swapping it once they load would load a page for nothing.
  if (previews.data === undefined && !previews.isError)
    return (
      <div className="design-tab">
        <div className="design-stage">
          <PreviewEmpty action={<Spinner label="Loading the preview" />} />
        </div>
      </div>
    );
  if (selected && target?.kind === "simulator")
    return (
      <SimulatorPreview
        key={`${selected.server.id} ${target.udid}`}
        streamId={streamId}
        serverId={selected.server.id}
        udid={target.udid}
        toolbar={toolbar}
        switcher={switcher}
        controls={controls}
        notice={notice}
      />
    );
  return (
    <PreviewBrowser
      // Each server keeps its own page and address.
      key={selected?.server.id ?? ""}
      streamId={streamId}
      storageKey={
        selected
          ? rememberedAddressKey(streamId, selected.server.id, servers[0]?.server.id)
          : `mergetray.preview-url.${streamId}`
      }
      toolbar={toolbar}
      stopped={owned ? false : state?.state === "stopped" ? true : undefined}
      url={configuredUrl === "" ? detectedUrl : configuredUrl}
      detectedUrl={detectedUrl}
      switcher={switcher}
      controls={controls}
      status={status}
      notice={notice}
      empty={empty}
    />
  );
}

/** What the setup agent is waiting on, such as saving the servers it found. */
function SetupApprovals({ sessionId }: { sessionId: SessionId }) {
  const detail = useSessionDetail(sessionId);
  // The request closed without an answer; it waits behind a notice.
  const [dismissed, setDismissed] = useState<string | null>(null);
  // Design stays mounted behind other tabs; the dialog waits until it's in front.
  const visible = usePanelVisible();
  if (!detail.data) return null;
  const pending = detail.data.approvals.filter((approval) => approval.status === "pending");
  // Saving servers gets its own dialog; anything else is answered in place.
  const setup = pending
    .map((approval) => ({
      approval,
      proposal: previewSetupProposal(approval.request.configuration),
    }))
    .find((entry) => entry.approval.kind === "workflow_change" && entry.proposal !== null);
  const others = pending.filter((approval) => approval !== setup?.approval);
  // No empty box, so the tab's gap doesn't add space for nothing.
  if (!setup?.proposal && others.length === 0) return null;
  return (
    <div className="preview-approvals">
      {setup?.proposal &&
        (dismissed === setup.approval.id || !visible ? (
          <Notice
            size="compact"
            action={{
              label: "Review",
              size: "compact",
              onClick: () => {
                setDismissed(null);
              },
            }}
          >
            {setup.proposal.kind === "unavailable"
              ? "The setup agent is waiting for you to mark the preview unavailable."
              : "The setup agent is waiting for you to save the servers it found."}
          </Notice>
        ) : (
          <PreviewSetupDialog
            approval={setup.approval}
            proposal={setup.proposal}
            onClose={() => {
              setDismissed(setup.approval.id);
            }}
          />
        ))}
      {others.length > 0 && (
        <PendingApprovals session={detail.data.summary.session} approvals={others} />
      )}
    </div>
  );
}

/** How a server is doing, in a word or two. */
function serverStatus(preview: ServerPreview): string {
  switch (preview.state.state) {
    case "stopped":
      return preview.archived ? "Removed" : "Stopped";
    case "starting":
      return "Starting";
    case "running":
      return "Running";
    case "cleanup_required":
      return "Needs cleanup";
  }
}

function ServerDot({ state }: { state: ServerState }) {
  return <span className="server-dot" data-state={state.state} aria-hidden />;
}

/** Every server this stream can run: what each runs, how it's doing, and Start. */
function ServerTable({
  servers,
  selectedId,
  busy,
  onSelect,
  onStart,
  onStop,
  footer,
}: {
  servers: readonly ServerPreview[];
  selectedId: ServerId | undefined;
  busy: boolean;
  onSelect: (id: ServerId) => void;
  onStart: (id: ServerId) => void;
  onStop: (id: ServerId) => void;
  /** Shown under the table. */
  footer?: ReactNode;
}) {
  return (
    <>
      <div className="data-table-wrap server-list">
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Command</th>
              <th scope="col">Status</th>
              <th scope="col">
                <span className="sr-only">Actions</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {servers.map((preview) => {
              const { server } = preview;
              const running = preview.state.state !== "stopped";
              return (
                <tr key={server.id} aria-current={server.id === selectedId ? "true" : undefined}>
                  <td>
                    <button
                      type="button"
                      className="server-list-name"
                      onClick={() => {
                        onSelect(server.id);
                      }}
                    >
                      {server.name}
                    </button>
                  </td>
                  <td className="mono server-list-command" title={server.command}>
                    {server.command}
                  </td>
                  <td>
                    <span className="server-switch">
                      <ServerDot state={preview.state} />
                      {serverStatus(preview)}
                    </span>
                  </td>
                  <td>
                    {running ? (
                      <Button
                        variant="ghost"
                        size="compact"
                        iconLeft={<StopIcon />}
                        disabled={busy}
                        onClick={() => {
                          onStop(server.id);
                        }}
                      >
                        Stop
                      </Button>
                    ) : (
                      <Button
                        variant="outline"
                        size="compact"
                        iconLeft={<PlayIcon />}
                        title={`Start: ${server.command}`}
                        disabled={busy || preview.archived}
                        onClick={() => {
                          onStart(server.id);
                        }}
                      >
                        Start
                      </Button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {footer}
    </>
  );
}

/** Streams whose Start asked setup to find the servers, so the only one starts once they're saved. */
const startAfterSetup = new Set<string>();

/** Engraved on the build module's top cover, before and after the servers are found. */
const MODULE_LABEL = "Design, Build & Preview";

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
      <ExplodedModule variant="build" label={MODULE_LABEL} fill>
        {action}
        {children && <p>{children}</p>}
      </ExplodedModule>
    </div>
  );
}

/** Once servers are being found, found, or run: the module above whatever the
 *  tab says. Every such state renders this at the same place, so the module
 *  stays put while the state changes under it. It fills only the room the
 *  content under it leaves, so pulling it apart never pushes that content off. */
function PreviewStage({ children }: { children: ReactNode }) {
  return (
    <div className="preview-empty preview-stage">
      <ExplodedModule variant="build" label={MODULE_LABEL} fill />
      {children}
    </div>
  );
}

/** The tab's centered call to action while no page is open. */
function PreviewEmpty(props: {
  action?: ReactNode;
  title?: string;
  hint?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="preview-empty">
      <PreviewEmptyContent {...props} />
    </div>
  );
}

function PreviewEmptyContent({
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
    <>
      {action}
      {title && <strong>{title}</strong>}
      {children && <p>{children}</p>}
      {hint && <div className="preview-empty-hint">{hint}</div>}
    </>
  );
}

function PreviewCleanup({
  name,
  command,
  detail,
  output,
  error,
  pending,
  onStop,
}: {
  name: string;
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
      <strong>{name} resources</strong>
      <p>{detail}</p>
      <form
        className="flex w-full max-w-xl flex-col gap-2 pt-2"
        onSubmit={(event) => {
          event.preventDefault();
          onStop(teardown);
        }}
      >
        <TextInput
          label={`${name} teardown command`}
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
  /** Where the address the person chose is remembered. */
  storageKey: string;
  toolbar: HTMLElement | null | undefined;
  stopped: boolean | undefined;
  url: string;
  detectedUrl: string;
  /** Picks which server's page shows, when there are several. */
  switcher: ReactNode;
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
  storageKey,
  toolbar,
  stopped,
  url,
  detectedUrl,
  switcher,
  controls,
  status,
  notice,
  empty,
}: PreviewBrowserProps) {
  // An address the person chose for this stream. Teardown forgets it by
  // saving "", which counts as none, so the running preview's own address opens.
  const [remembered] = useState(() => {
    const saved = readStored(storageKey);
    return saved === "" ? null : saved;
  });
  const [manual, setManual] = useState(Boolean(remembered));
  // The page last shown on this server, so the tab opens where it was left.
  const lastKey = `${storageKey}.last`;
  const initial = remembered ?? resumedPage(readStored(lastKey), url);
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
  useEffect(() => {
    if (current) writeStored(lastKey, current);
  }, [lastKey, current]);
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
      writeStored(lastKey, "");
    }
  }
  if (!stopped && url && url !== source) {
    setSource(url);
    if (!manual) {
      const next = resumedPage(readStored(lastKey), url);
      setAddress(next);
      setCurrent(next);
      setPage({ src: next, load: page.load + 1, look });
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
      {switcher && <div className="flex-none">{switcher}</div>}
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
            onLoad={(event) => {
              // From now on, white under a page without a background of its own (styles.css).
              event.currentTarget.dataset["loaded"] = "true";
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
