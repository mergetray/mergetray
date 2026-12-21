import { useEffect, useState } from "react";
import { apiErrorOf } from "../api";
import {
  useConnectRemoteHost,
  useDeviceIdentity,
  useDisconnectRemoteHost,
  useDispatch,
  usePairRemoteHost,
  useRemoteAccessState,
  useRemoteConnections,
  useTailscaleDiscovery,
} from "../api/queries";
import type { DiscoveredTailscalePeer } from "../bindings/DiscoveredTailscalePeer";
import type { PairedDevice } from "../bindings/PairedDevice";
import type { RemoteConnectionErrorCode } from "../bindings/RemoteConnectionErrorCode";
import type { RemoteConnectionState } from "../bindings/RemoteConnectionState";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RemoteHostStatus } from "../bindings/RemoteHostStatus";
import type { RemotePairTarget } from "../bindings/RemotePairTarget";
import type { TailscaleDiscovery } from "../bindings/TailscaleDiscovery";
import { relativeTime } from "../lib/format";
import { Badge, type BadgeTone } from "./Badge";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";
import { EmptyState } from "./EmptyState";
import { ErrorNotice } from "./ErrorNotice";
import { Field } from "./Field";
import { MonitorIcon, RefreshIcon } from "./Icons";
import { Modal } from "./Modal";
import { Notice } from "./Notice";
import { SettingsGroup } from "./SettingsGroup";
import { Spinner } from "./Spinner";
import { StatusDot, StatusSpinner } from "./StatusDot";
import { Switch } from "./Switch";
import { TextInput } from "./TextInput";

interface GeneratedPairingCode {
  code: string;
  createdAt: number;
  expiresAt: number;
}

type PairModalTarget =
  | {
      kind: "tailscale_peer";
      nodeId: string;
      peerName: string;
      ip: string | null;
      initialPort: string;
      title: string;
    }
  | {
      kind: "address";
      initialAddress: string;
      title: string;
    };

function formatCountdown(remainingMs: number): string {
  const totalSeconds = Math.max(0, Math.ceil(remainingMs / 1000));
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  if (minutes > 0) return `${String(minutes)}m ${String(seconds).padStart(2, "0")}s`;
  return `${String(seconds)}s`;
}

function connectionErrorLabel(code: RemoteConnectionErrorCode): string {
  switch (code) {
    case "revoked":
      return "Revoked";
    case "auth_failed":
      return "Authentication failed";
    case "version_mismatch":
      return "Version mismatch";
    case "protocol_mismatch":
      return "Protocol mismatch";
    case "host_disabled":
      return "Host disabled";
    case "host_identity_mismatch":
      return "Identity mismatch";
    case "protocol_error":
      return "Connection error";
  }
}

function connectionStatusBadge(state: RemoteConnectionState): {
  label: string;
  tone: BadgeTone;
  spinning: boolean;
} {
  switch (state.state) {
    case "connected":
      return { label: "Connected", tone: "success", spinning: false };
    case "connecting":
      return { label: "Connecting", tone: "accent", spinning: true };
    case "reconnecting":
      return { label: "Reconnecting", tone: "warning", spinning: true };
    case "offline":
      return { label: "Offline", tone: "muted", spinning: false };
    case "disconnected":
      return { label: "Disconnected", tone: "muted", spinning: false };
    case "error":
      return { label: connectionErrorLabel(state.code), tone: "danger", spinning: false };
  }
}

function hostStatusSummary(
  status: RemoteHostStatus,
  enabled: boolean,
): { label: string; tone: BadgeTone; spinning: boolean } {
  switch (status.state) {
    case "listening":
      return { label: "Listening", tone: "success", spinning: false };
    case "error":
      return { label: "Error", tone: "danger", spinning: false };
    case "disabled":
      return enabled
        ? { label: "Starting", tone: "accent", spinning: true }
        : { label: "Off", tone: "muted", spinning: false };
  }
}

function needsRePair(state: RemoteConnectionState): boolean {
  return state.state === "error" && (state.code === "revoked" || state.code === "auth_failed");
}

function tailscaleSummaryLine(discovery: TailscaleDiscovery | undefined): string | null {
  if (discovery === undefined) return null;
  switch (discovery.state) {
    case "not_installed":
      return "Tailscale is not installed or not on PATH.";
    case "not_running":
      return discovery.message;
    case "error":
      return discovery.message;
    case "running": {
      const parts: string[] = [];
      if (discovery.selfName) parts.push(discovery.selfName);
      if (discovery.selfIp) parts.push(discovery.selfIp);
      if (discovery.tailnetName) parts.push(discovery.tailnetName);
      return parts.length > 0 ? `Tailscale: ${parts.join(" · ")}` : "Tailscale is running.";
    }
  }
}

function extractPortFromAddress(address: string | null): string {
  if (address === null) return "";
  const colon = address.lastIndexOf(":");
  if (colon === -1) return "";
  return address.slice(colon + 1);
}

/** Settings tab for hosting remote access on this computer and connecting to other computers. */
export function RemoteAccessSettings() {
  const deviceQuery = useDeviceIdentity();
  const stateQuery = useRemoteAccessState();
  const connectionsQuery = useRemoteConnections();
  const discoveryQuery = useTailscaleDiscovery();

  const renameDevice = useDispatch();
  const toggleHost = useDispatch();
  const createCode = useDispatch();
  const cancelCode = useDispatch();
  const revokeDevice = useDispatch();
  const removeHost = useDispatch();

  const connectHost = useConnectRemoteHost();
  const disconnectHost = useDisconnectRemoteHost();

  const [nameDraft, setNameDraft] = useState<string | null>(null);
  const [generatedCode, setGeneratedCode] = useState<GeneratedPairingCode | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [pairTarget, setPairTarget] = useState<PairModalTarget | null>(null);
  const [revokingDevice, setRevokingDevice] = useState<PairedDevice | null>(null);
  const [removingHost, setRemovingHost] = useState<RemoteHostConnectionStatus | null>(null);
  const [busyHostId, setBusyHostId] = useState<string | null>(null);

  const device = deviceQuery.data;
  const accessState = stateQuery.data;
  const connections = connectionsQuery.data ?? [];
  const discovery = discoveryQuery.data;

  const activePairingCode = accessState?.activePairingCode ?? null;
  const activeCodeExpiresAt =
    activePairingCode !== null && activePairingCode.expiresAt > now
      ? activePairingCode.expiresAt
      : null;

  useEffect(() => {
    if (activeCodeExpiresAt === null) return;
    const timer = setInterval(() => {
      setNow(Date.now());
    }, 1000);
    return () => {
      clearInterval(timer);
    };
  }, [activeCodeExpiresAt]);

  const visibleGeneratedCode =
    accessState?.config.enabled === true &&
    activePairingCode !== null &&
    generatedCode?.createdAt === activePairingCode.createdAt &&
    generatedCode.expiresAt > now
      ? generatedCode
      : null;

  const hiddenActiveCode =
    accessState?.config.enabled === true &&
    activePairingCode !== null &&
    activePairingCode.expiresAt > now &&
    visibleGeneratedCode === null
      ? activePairingCode
      : null;

  const currentName = device?.name ?? "";
  const displayedName = nameDraft ?? currentName;
  const trimmedName = displayedName.trim();
  const canSaveName =
    device !== undefined &&
    !renameDevice.isPending &&
    trimmedName.length > 0 &&
    trimmedName !== currentName;

  const handleRenameSubmit = () => {
    if (!canSaveName) return;
    renameDevice.mutate(
      { type: "rename_device", name: trimmedName },
      {
        onSuccess: () => {
          setNameDraft(null);
        },
      },
    );
  };

  const handleGenerateCode = () => {
    createCode.mutate(
      { type: "create_pairing_code" },
      {
        onSuccess: (outcome) => {
          if (outcome.type === "pairing_code_created") {
            setNow(Date.now());
            setGeneratedCode({
              code: outcome.code,
              createdAt: outcome.createdAt,
              expiresAt: outcome.expiresAt,
            });
          }
        },
      },
    );
  };

  const handleCancelCode = () => {
    cancelCode.mutate(
      { type: "cancel_pairing_code" },
      {
        onSuccess: () => {
          setGeneratedCode(null);
        },
      },
    );
  };

  const openRePairForHost = (host: RemoteHostConnectionStatus) => {
    if (host.tailscaleNodeId !== null) {
      const peer =
        discovery?.state === "running"
          ? discovery.peers.find((candidate) => candidate.nodeId === host.tailscaleNodeId)
          : undefined;
      setPairTarget({
        kind: "tailscale_peer",
        nodeId: host.tailscaleNodeId,
        peerName: host.name,
        ip: peer?.ip ?? null,
        initialPort: extractPortFromAddress(host.address),
        title: `Re-pair ${host.name}`,
      });
      return;
    }
    setPairTarget({
      kind: "address",
      initialAddress: host.address ?? "",
      title: `Re-pair ${host.name}`,
    });
  };

  const hostBadge =
    accessState !== undefined
      ? hostStatusSummary(accessState.hostStatus, accessState.config.enabled)
      : null;

  const tailscaleLine = tailscaleSummaryLine(discovery);

  return (
    <div className="settings-panel">
      {deviceQuery.isError && <ErrorNotice error={apiErrorOf(deviceQuery.error)} />}
      {stateQuery.isError && <ErrorNotice error={apiErrorOf(stateQuery.error)} />}
      {connectionsQuery.isError && <ErrorNotice error={apiErrorOf(connectionsQuery.error)} />}

      <SettingsGroup
        id="remote-device-heading"
        title="This computer"
        description="The name other computers see when paired with this Mac."
      >
        {deviceQuery.isPending ? (
          <Spinner label="Loading device identity" />
        ) : (
          <form
            className="flex flex-col gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              handleRenameSubmit();
            }}
          >
            <div className="flex items-end gap-2">
              <Field label="Device name">
                <TextInput
                  label="Device name"
                  value={displayedName}
                  onChange={setNameDraft}
                  placeholder="My Mac"
                  disabled={renameDevice.isPending}
                />
              </Field>
              <Button
                type="submit"
                variant="outline"
                size="large"
                loading={renameDevice.isPending}
                disabled={!canSaveName}
              >
                Save
              </Button>
            </div>
            {renameDevice.isError && <ErrorNotice error={apiErrorOf(renameDevice.error)} />}
          </form>
        )}
      </SettingsGroup>

      <SettingsGroup
        id="remote-host-heading"
        title="Host remote access"
        description="Let your other computers open and work in streams on this Mac."
      >
        {stateQuery.isPending ? (
          <Spinner label="Loading remote access settings" />
        ) : accessState !== undefined ? (
          <div className="flex flex-col gap-4">
            <div className="flex flex-col gap-1">
              <Switch
                checked={accessState.config.enabled}
                onChange={(enabled) => {
                  toggleHost.mutate(
                    { type: "set_remote_access_config", enabled, port: null },
                    {
                      onSuccess: () => {
                        if (!enabled) setGeneratedCode(null);
                      },
                    },
                  );
                }}
                label="Allow remote access to this computer"
                disabled={toggleHost.isPending}
              />
              <p className="text-[var(--text-muted)]">
                Binds only to your Tailscale IP. Other computers must pair with a one-time code.
              </p>
            </div>
            {toggleHost.isError && <ErrorNotice error={apiErrorOf(toggleHost.error)} />}

            <div className="flex flex-col gap-2 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] p-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <span className="font-medium">Host listener</span>
                  {hostBadge !== null && (
                    <Badge tone={hostBadge.tone}>
                      {hostBadge.spinning ? <StatusSpinner /> : <StatusDot tone={hostBadge.tone} />}
                      {hostBadge.label}
                    </Badge>
                  )}
                </div>
                {accessState.hostStatus.state === "listening" && (
                  <div className="flex items-center gap-1">
                    <span className="mono text-[12px] text-[var(--text-muted)] select-text">
                      {accessState.hostStatus.address}
                    </span>
                    <CopyButton text={accessState.hostStatus.address} what="host address" />
                  </div>
                )}
              </div>
              {tailscaleLine !== null && (
                <p className="text-[12.5px] text-[var(--text-muted)]">{tailscaleLine}</p>
              )}
              {accessState.hostStatus.state === "error" && (
                <Notice tone="danger" size="compact">
                  <p>{accessState.hostStatus.message}</p>
                </Notice>
              )}
              {discovery?.state === "running" && discovery.health.length > 0 && (
                <Notice tone="warning" size="compact">
                  <p>{discovery.health.join(" ")}</p>
                </Notice>
              )}
            </div>

            {accessState.config.enabled && (
              <div className="flex flex-col gap-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <h3>Pairing code</h3>
                    <p className="text-[var(--text-muted)]">
                      Enter this one-time code on another computer to pair it with this Mac.
                    </p>
                  </div>
                  {visibleGeneratedCode === null && hiddenActiveCode === null && (
                    <Button
                      variant="outline"
                      size="standard"
                      loading={createCode.isPending}
                      onClick={handleGenerateCode}
                    >
                      Generate pairing code
                    </Button>
                  )}
                </div>

                {createCode.isError && <ErrorNotice error={apiErrorOf(createCode.error)} />}
                {cancelCode.isError && <ErrorNotice error={apiErrorOf(cancelCode.error)} />}

                {visibleGeneratedCode !== null && (
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface-muted)] px-3.5 py-3">
                    <div className="flex flex-col gap-0.5">
                      <div className="flex items-center gap-1.5">
                        <span className="mono text-[18px] font-semibold tracking-wider select-text">
                          {visibleGeneratedCode.code}
                        </span>
                        <CopyButton text={visibleGeneratedCode.code} what="pairing code" />
                      </div>
                      <span className="text-[12px] text-[var(--text-muted)]">
                        Expires in {formatCountdown(visibleGeneratedCode.expiresAt - now)} · Single
                        use
                      </span>
                    </div>
                    <div className="flex items-center gap-2">
                      <Button
                        variant="outline"
                        size="compact"
                        loading={createCode.isPending}
                        onClick={handleGenerateCode}
                      >
                        New code
                      </Button>
                      <Button
                        variant="ghost"
                        size="compact"
                        loading={cancelCode.isPending}
                        onClick={handleCancelCode}
                      >
                        Cancel code
                      </Button>
                    </div>
                  </div>
                )}

                {hiddenActiveCode !== null && (
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] px-3.5 py-2.5">
                    <p className="text-[var(--text-muted)]">
                      A pairing code is active (expires in{" "}
                      {formatCountdown(hiddenActiveCode.expiresAt - now)}). Codes are only shown
                      once when generated.
                    </p>
                    <div className="flex items-center gap-2">
                      <Button
                        variant="outline"
                        size="compact"
                        loading={createCode.isPending}
                        onClick={handleGenerateCode}
                      >
                        Generate new code
                      </Button>
                      <Button
                        variant="ghost"
                        size="compact"
                        loading={cancelCode.isPending}
                        onClick={handleCancelCode}
                      >
                        Cancel code
                      </Button>
                    </div>
                  </div>
                )}
              </div>
            )}

            <div className="flex flex-col gap-2">
              <h3>Paired computers</h3>
              {accessState.pairedDevices.length === 0 ? (
                <p className="text-[var(--text-muted)]">
                  No paired computers yet. Generate a pairing code to connect another computer.
                </p>
              ) : (
                <ul className="m-0 flex list-none flex-col gap-2 p-0">
                  {accessState.pairedDevices.map((paired) => (
                    <li
                      key={paired.deviceId}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] px-3 py-2.5"
                    >
                      <div className="flex min-w-0 items-center gap-2.5">
                        <MonitorIcon className="shrink-0 text-[var(--text-muted)]" />
                        <div className="flex min-w-0 flex-col">
                          <span className="truncate font-medium">{paired.name}</span>
                          <span className="text-[12px] text-[var(--text-muted)]">
                            Paired {relativeTime(paired.pairedAt)}
                            {paired.lastSeenAt !== null
                              ? ` · Last seen ${relativeTime(paired.lastSeenAt)}`
                              : " · Never connected"}
                          </span>
                        </div>
                      </div>
                      <Button
                        variant="outline"
                        size="compact"
                        onClick={() => {
                          revokeDevice.reset();
                          setRevokingDevice(paired);
                        }}
                      >
                        Revoke
                      </Button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </div>
        ) : null}
      </SettingsGroup>

      <SettingsGroup
        id="remote-connections-heading"
        title="Connected computers"
        description="Remote computers paired with this Mac."
      >
        <div className="flex flex-col gap-2.5">
          {connectHost.isError && <ErrorNotice error={apiErrorOf(connectHost.error)} />}
          {disconnectHost.isError && <ErrorNotice error={apiErrorOf(disconnectHost.error)} />}

          {connectionsQuery.isPending ? (
            <Spinner label="Loading remote connections" />
          ) : connections.length === 0 ? (
            <EmptyState
              size="inline"
              title="No connected computers"
              description="Pair with a computer on Tailscale or by host:port below."
            />
          ) : (
            <ul className="m-0 flex list-none flex-col gap-2 p-0">
              {connections.map((conn) => {
                const badge = connectionStatusBadge(conn.state);
                const hostBusy =
                  busyHostId === conn.deviceId &&
                  (connectHost.isPending || disconnectHost.isPending);
                const canConnect =
                  conn.state.state === "disconnected" ||
                  conn.state.state === "offline" ||
                  conn.state.state === "reconnecting" ||
                  conn.state.state === "error";
                const canDisconnect =
                  conn.state.state === "connected" ||
                  conn.state.state === "connecting" ||
                  conn.state.state === "reconnecting" ||
                  conn.state.state === "offline";
                const showRePair = needsRePair(conn.state);
                const addressLabel =
                  conn.state.state === "connected"
                    ? conn.state.address
                    : (conn.address ?? (conn.tailscaleNodeId !== null ? "Tailscale" : null));

                return (
                  <li
                    key={conn.deviceId}
                    className="flex flex-col gap-2 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] px-3 py-2.5"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2.5">
                        <MonitorIcon className="shrink-0 text-[var(--text-muted)]" />
                        <div className="flex min-w-0 flex-col">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="truncate font-medium">{conn.name}</span>
                            <Badge tone={badge.tone}>
                              {badge.spinning ? <StatusSpinner /> : <StatusDot tone={badge.tone} />}
                              {badge.label}
                            </Badge>
                          </div>
                          <span className="text-[12px] text-[var(--text-muted)]">
                            {addressLabel !== null && <span className="mono">{addressLabel}</span>}
                            {conn.lastConnectedAt !== null && (
                              <>
                                {addressLabel !== null ? " · " : ""}
                                Last connected {relativeTime(conn.lastConnectedAt)}
                              </>
                            )}
                          </span>
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        {showRePair && (
                          <Button
                            variant="outline"
                            size="compact"
                            disabled={hostBusy}
                            onClick={() => {
                              openRePairForHost(conn);
                            }}
                          >
                            Re-pair
                          </Button>
                        )}
                        {canConnect && (
                          <Button
                            variant="outline"
                            size="compact"
                            loading={hostBusy && connectHost.isPending}
                            disabled={hostBusy}
                            onClick={() => {
                              disconnectHost.reset();
                              setBusyHostId(conn.deviceId);
                              connectHost.mutate(conn.deviceId, {
                                onSettled: () => {
                                  setBusyHostId(null);
                                },
                              });
                            }}
                          >
                            {conn.state.state === "error" ? "Retry" : "Connect"}
                          </Button>
                        )}
                        {canDisconnect && (
                          <Button
                            variant="outline"
                            size="compact"
                            loading={hostBusy && disconnectHost.isPending}
                            disabled={hostBusy}
                            onClick={() => {
                              connectHost.reset();
                              setBusyHostId(conn.deviceId);
                              disconnectHost.mutate(conn.deviceId, {
                                onSettled: () => {
                                  setBusyHostId(null);
                                },
                              });
                            }}
                          >
                            Disconnect
                          </Button>
                        )}
                        <Button
                          variant="ghost"
                          size="compact"
                          disabled={hostBusy}
                          onClick={() => {
                            removeHost.reset();
                            setRemovingHost(conn);
                          }}
                        >
                          Remove
                        </Button>
                      </div>
                    </div>

                    {(conn.state.state === "reconnecting" || conn.state.state === "offline") && (
                      <p className="text-[12px] text-[var(--text-muted)]">{conn.state.reason}</p>
                    )}
                    {conn.state.state === "error" && (
                      <Notice tone="danger" size="compact">
                        <p>{conn.state.message}</p>
                      </Notice>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </SettingsGroup>

      <SettingsGroup
        id="remote-pair-heading"
        title="Pair a computer"
        description="Discover computers on your Tailscale network or connect directly by host:port."
      >
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <span className="font-medium">Tailscale peers</span>
              {discovery?.state === "running" && discovery.tailnetName !== null && (
                <Badge tone="neutral">{discovery.tailnetName}</Badge>
              )}
            </div>
            <div className="flex items-center gap-2">
              <Button
                variant="outline"
                size="compact"
                iconLeft={<RefreshIcon />}
                loading={discoveryQuery.isFetching}
                onClick={() => {
                  void discoveryQuery.refetch();
                }}
              >
                Refresh
              </Button>
              <Button
                variant="outline"
                size="compact"
                onClick={() => {
                  setPairTarget({
                    kind: "address",
                    initialAddress: "",
                    title: "Pair by address",
                  });
                }}
              >
                Pair by address
              </Button>
            </div>
          </div>

          {discoveryQuery.isError ? (
            <ErrorNotice error={apiErrorOf(discoveryQuery.error)} />
          ) : discoveryQuery.isPending ? (
            <Spinner label="Discovering Tailscale peers" />
          ) : discovery !== undefined ? (
            <TailscalePeerList
              discovery={discovery}
              connections={connections}
              onPairPeer={(peer, existing) => {
                setPairTarget({
                  kind: "tailscale_peer",
                  nodeId: peer.nodeId,
                  peerName: peer.name,
                  ip: peer.ip,
                  initialPort: extractPortFromAddress(existing?.address ?? null),
                  title: existing !== undefined ? `Re-pair ${peer.name}` : `Pair with ${peer.name}`,
                });
              }}
            />
          ) : null}
        </div>
      </SettingsGroup>

      {pairTarget !== null && (
        <PairHostModal
          key={
            pairTarget.kind === "tailscale_peer"
              ? `ts:${pairTarget.nodeId}:${pairTarget.initialPort}`
              : `addr:${pairTarget.initialAddress}`
          }
          target={pairTarget}
          onClose={() => {
            setPairTarget(null);
          }}
        />
      )}

      {revokingDevice !== null && (
        <Modal
          open
          busy={revokeDevice.isPending}
          title={`Revoke ${revokingDevice.name}?`}
          onClose={() => {
            setRevokingDevice(null);
          }}
          footer={
            <>
              <Button
                variant="outline"
                size="large"
                disabled={revokeDevice.isPending}
                onClick={() => {
                  setRevokingDevice(null);
                }}
              >
                Cancel
              </Button>
              <Button
                variant="solid"
                size="large"
                loading={revokeDevice.isPending}
                onClick={() => {
                  revokeDevice.mutate(
                    { type: "revoke_paired_device", deviceId: revokingDevice.deviceId },
                    {
                      onSuccess: () => {
                        setRevokingDevice(null);
                      },
                    },
                  );
                }}
              >
                Revoke
              </Button>
            </>
          }
        >
          <p className="text-[var(--text-muted)]">
            Disconnects {revokingDevice.name} immediately and deletes its token. You&apos;ll need a
            new pairing code to connect it again.
          </p>
          {revokeDevice.isError && <ErrorNotice error={apiErrorOf(revokeDevice.error)} />}
        </Modal>
      )}

      {removingHost !== null && (
        <Modal
          open
          busy={removeHost.isPending}
          title={`Remove ${removingHost.name}?`}
          onClose={() => {
            setRemovingHost(null);
          }}
          footer={
            <>
              <Button
                variant="outline"
                size="large"
                disabled={removeHost.isPending}
                onClick={() => {
                  setRemovingHost(null);
                }}
              >
                Cancel
              </Button>
              <Button
                variant="solid"
                size="large"
                loading={removeHost.isPending}
                onClick={() => {
                  removeHost.mutate(
                    { type: "remove_remote_host", deviceId: removingHost.deviceId },
                    {
                      onSuccess: () => {
                        setRemovingHost(null);
                      },
                    },
                  );
                }}
              >
                Remove
              </Button>
            </>
          }
        >
          <p className="text-[var(--text-muted)]">
            Disconnects from {removingHost.name} and forgets its pairing token on this Mac. Streams
            on {removingHost.name} are not changed.
          </p>
          {removeHost.isError && <ErrorNotice error={apiErrorOf(removeHost.error)} />}
        </Modal>
      )}
    </div>
  );
}

function TailscalePeerList({
  discovery,
  connections,
  onPairPeer,
}: {
  discovery: TailscaleDiscovery;
  connections: readonly RemoteHostConnectionStatus[];
  onPairPeer: (
    peer: DiscoveredTailscalePeer,
    existing: RemoteHostConnectionStatus | undefined,
  ) => void;
}) {
  switch (discovery.state) {
    case "not_installed":
      return (
        <p className="text-[var(--text-muted)]">
          Tailscale is not installed. Install and sign in to Tailscale for automatic discovery, or
          use Pair by address for an SSH tunnel or another VPN.
        </p>
      );
    case "not_running":
      return (
        <Notice tone="warning" size="compact">
          <p>{discovery.message}</p>
        </Notice>
      );
    case "error":
      return (
        <Notice tone="danger" size="compact">
          <p>{discovery.message}</p>
        </Notice>
      );
    case "running":
      if (discovery.peers.length === 0) {
        return (
          <EmptyState
            size="inline"
            title="No other computers found on Tailscale"
            description="Sign in to Tailscale on your other computer, or use Pair by address."
          />
        );
      }
      return (
        <ul className="m-0 flex list-none flex-col gap-2 p-0">
          {discovery.peers.map((peer) => {
            const existing = connections.find((conn) => conn.tailscaleNodeId === peer.nodeId);
            const canPair = peer.online && peer.ip !== null;
            const existingNeedsRePair = existing !== undefined && needsRePair(existing.state);
            const meta = [peer.os, peer.ip].filter((part): part is string => part !== null);

            return (
              <li
                key={peer.nodeId}
                className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] px-3 py-2.5"
              >
                <div className="flex min-w-0 items-center gap-2.5">
                  <StatusDot tone={peer.online ? "success" : "muted"} />
                  <div className="flex min-w-0 flex-col">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate font-medium">{peer.name}</span>
                      {!peer.online && <Badge tone="muted">Offline</Badge>}
                    </div>
                    {meta.length > 0 && (
                      <span className="text-[12px] text-[var(--text-muted)]">
                        {meta.join(" · ")}
                      </span>
                    )}
                  </div>
                </div>
                {existing !== undefined && !existingNeedsRePair ? (
                  <Badge tone="neutral">Paired</Badge>
                ) : (
                  <Button
                    variant="outline"
                    size="compact"
                    disabled={!canPair}
                    {...(canPair
                      ? {}
                      : {
                          title: !peer.online
                            ? `${peer.name} is offline on Tailscale`
                            : `${peer.name} has no Tailscale IP address`,
                        })}
                    onClick={() => {
                      onPairPeer(peer, existing);
                    }}
                  >
                    {existingNeedsRePair ? "Re-pair" : "Pair"}
                  </Button>
                )}
              </li>
            );
          })}
        </ul>
      );
  }
}

function PairHostModal({ target, onClose }: { target: PairModalTarget; onClose: () => void }) {
  const pairHost = usePairRemoteHost();
  const [address, setAddress] = useState(target.kind === "address" ? target.initialAddress : "");
  const [portText, setPortText] = useState(
    target.kind === "tailscale_peer" ? target.initialPort : "",
  );
  const [code, setCode] = useState("");

  const trimmedCode = code.trim();
  const trimmedAddress = address.trim();
  const trimmedPort = portText.trim();
  const parsedPort =
    trimmedPort.length === 0 ? null : /^\d+$/.test(trimmedPort) ? Number(trimmedPort) : Number.NaN;
  const portValid =
    parsedPort === null || (Number.isInteger(parsedPort) && parsedPort >= 1 && parsedPort <= 65535);

  const canSubmit =
    !pairHost.isPending &&
    trimmedCode.length > 0 &&
    (target.kind === "tailscale_peer" ? portValid : trimmedAddress.length > 0);

  const submit = () => {
    if (!canSubmit) return;
    const pairTarget: RemotePairTarget =
      target.kind === "tailscale_peer"
        ? { kind: "tailscale_peer", nodeId: target.nodeId, port: parsedPort }
        : { kind: "address", address: trimmedAddress };
    pairHost.mutate(
      { target: pairTarget, code: trimmedCode },
      {
        onSuccess: onClose,
      },
    );
  };

  return (
    <Modal
      open
      busy={pairHost.isPending}
      title={target.title}
      description={
        target.kind === "tailscale_peer"
          ? `Enter the one-time pairing code shown on ${target.peerName}${target.ip !== null ? ` (${target.ip})` : ""}.`
          : "Enter the host's address and one-time pairing code."
      }
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={pairHost.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            size="large"
            loading={pairHost.isPending}
            disabled={!canSubmit}
            onClick={submit}
          >
            Pair
          </Button>
        </>
      }
    >
      {target.kind === "address" && (
        <Field
          label="Host address"
          help="host:port (for example, 100.64.0.1:47323 or 127.0.0.1:47323 for an SSH tunnel)."
        >
          <TextInput
            label="Host address"
            value={address}
            onChange={setAddress}
            placeholder="100.64.0.1:47323"
            mono
            noAutoCorrect
            autoFocus
            disabled={pairHost.isPending}
            onSubmit={submit}
          />
        </Field>
      )}

      <Field
        label="Pairing code"
        help="8-character code from Settings → Remote access on the host."
      >
        <TextInput
          label="Pairing code"
          value={code}
          onChange={setCode}
          placeholder="XXXX-XXXX"
          mono
          noAutoCorrect
          autoFocus={target.kind === "tailscale_peer"}
          disabled={pairHost.isPending}
          onSubmit={submit}
        />
      </Field>

      {target.kind === "tailscale_peer" && (
        <Field
          label="Port"
          optional
          help="Leave blank for the default port (47323)."
          {...(portValid ? {} : { error: "Port must be between 1 and 65535." })}
        >
          <TextInput
            label="Port"
            value={portText}
            onChange={setPortText}
            placeholder="47323"
            mono
            noAutoCorrect
            disabled={pairHost.isPending}
            onSubmit={submit}
          />
        </Field>
      )}

      {pairHost.isError && <ErrorNotice error={apiErrorOf(pairHost.error)} />}
    </Modal>
  );
}
