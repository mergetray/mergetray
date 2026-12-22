import type { DeviceId } from "../bindings/DeviceId";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { StreamId } from "../bindings/StreamId";
import { useDispatch } from "../api/queries";
import { offlineDeviceName, streamDeviceLabel } from "../lib/devices";
import { relativeTime } from "../lib/format";
import { Chip } from "./Chip";
import { EmptyState } from "./EmptyState";
import { Menu } from "./Menu";

const phases = [
  ["local_work", "Streams without a PR"],
  ["ready_to_merge", "Ready to merge"],
  ["in_review", "In review"],
  ["draft", "Draft"],
  ["terminal", "Recently merged or closed"],
] as const;

export function OverviewPulls({
  streams,
  teamOnly,
  localDeviceId,
  remoteConnections = [],
  onSelectStream,
}: {
  streams: StreamSummary[];
  teamOnly: boolean;
  localDeviceId?: DeviceId | undefined;
  remoteConnections?: readonly RemoteHostConnectionStatus[];
  onSelectStream: (id: StreamId) => void;
}) {
  const dispatch = useDispatch(undefined, { errorNotice: "global" });
  const filtered = streams.filter((s) => {
    if (
      (!teamOnly && s.status.pullRequest === null) ||
      (teamOnly && s.status.involvement !== "team")
    )
      return false;
    return (
      !teamOnly ||
      s.status.lifecycle.state === "open" ||
      (s.status.recentlyFinished &&
        s.status.pullRequest !== null &&
        s.status.pullRequest.state !== "open")
    );
  });
  return (
    <section className="section">
      {filtered.length === 0 && (
        <EmptyState title={teamOnly ? "No Team streams." : "No pull requests."} />
      )}
      {phases.map(([phase, label]) => {
        const rows = filtered
          .filter((s) =>
            phase === "terminal"
              ? s.status.pullRequest !== null && s.status.pullRequest.state !== "open"
              : phase === "local_work"
                ? s.status.pullRequest === null
                : s.status.delivery === phase,
          )
          .sort((a, b) => b.lastActivityAt - a.lastActivityAt);
        if (rows.length === 0) return null;
        return (
          <section className="section" key={phase}>
            <h2>
              {label} <Chip>{rows.length}</Chip>
            </h2>
            <div className="data-table-wrap">
              <table className="data-table snoozed-table overview-stream-table">
                <thead>
                  <tr>
                    <th>Stream</th>
                    <th>Author</th>
                    <th>Delivery</th>
                    <th>Updated</th>
                    <th>
                      <span className="sr-only">Actions</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((s) => {
                    const deviceLabel = streamDeviceLabel(s, localDeviceId, remoteConnections);
                    const offlineDevice = offlineDeviceName(s, localDeviceId, remoteConnections);
                    const offline = offlineDevice !== null;
                    return (
                      <tr key={s.stream.id} className={offline ? "overview-offline" : undefined}>
                        <td>
                          <div className="overview-title">
                            <button
                              type="button"
                              className={`snoozed-stream ${!offline && s.status.unreadSources.length > 0 ? "font-semibold" : "text-[var(--text-muted)]"}`}
                              onClick={() => {
                                onSelectStream(s.stream.id);
                              }}
                            >
                              {s.stream.title}
                            </button>
                            {deviceLabel !== null && (
                              <Chip
                                className="overview-device"
                                title={
                                  offline ? `${offlineDevice} is offline` : `On ${deviceLabel}`
                                }
                              >
                                {deviceLabel}
                              </Chip>
                            )}
                          </div>
                          {offline && (
                            <div className="overview-context overview-offline-note">
                              {offlineDevice} is offline
                            </div>
                          )}
                        </td>
                        <td>{s.status.pullRequest?.author ?? "Unknown"}</td>
                        <td>
                          <span>{s.status.delivery?.replaceAll("_", " ") ?? "No PR"}</span>
                          {s.status.pullRequest?.reviewRequestedFrom.map((login) => (
                            <div key={login} className="text-[var(--text-muted)]">
                              Review requested from {login}
                            </div>
                          ))}
                        </td>
                        <td>{relativeTime(s.lastActivityAt)}</td>
                        <td>
                          <Menu
                            label="Actions"
                            items={[
                              {
                                label:
                                  s.status.involvement === "team"
                                    ? "Move to Inbox"
                                    : "Move to Team",
                                onSelect: () => {
                                  dispatch.mutate({
                                    type: "set_involvement",
                                    streamId: s.stream.id,
                                    involvement: s.status.involvement === "team" ? "yours" : "team",
                                  });
                                },
                              },
                              ...(s.status.involvementOverride === null
                                ? []
                                : [
                                    {
                                      label: "Use automatic involvement",
                                      onSelect: () => {
                                        dispatch.mutate({
                                          type: "set_involvement",
                                          streamId: s.stream.id,
                                          involvement: null,
                                        });
                                      },
                                    },
                                  ]),
                            ]}
                          />
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </section>
        );
      })}
    </section>
  );
}
