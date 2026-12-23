import { apiErrorOf } from "../api";
import { useDispatch, useRepositories, useStreamDeviceContext, useStreams } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamId } from "../bindings/StreamId";
import { canChangeRepository, repositoryLabel } from "../lib/repository";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { PencilIcon } from "./Icons";
import { Menu, type MenuEntry } from "./Menu";
import { StreamKindProp } from "./StreamKindProp";
import { WorkType } from "./WorkType";

/**
 * The stream's properties under its title: repository, type, label and parent.
 * The parent's title opens it; the pencil beside it makes this a sub-stream of
 * another open stream, or a top-level one. A stream can't go under itself or
 * its own sub-streams.
 */
export function StreamParent({
  detail,
  onSelectStream,
}: {
  detail: StreamDetail;
  onSelectStream: (id: StreamId) => void;
}) {
  const { stream } = detail.summary;
  const deviceId = useStreamDeviceContext();
  const streams = useStreams();
  const repositories = useRepositories(deviceId);
  const movable = canChangeRepository(detail);
  const repoLabel =
    detail.repository === null ? "No repository" : repositoryLabel(detail.repository.repository);
  const dispatch = useDispatch();
  const parent = detail.ancestors.at(-1)?.stream ?? null;
  const below = new Set(detail.descendants.map((item) => item.summary.stream.id));
  const candidates = (streams.data ?? [])
    .filter(
      ({ stream: other, effectiveAttention, deviceId: otherDeviceId }) =>
        otherDeviceId === detail.summary.deviceId &&
        other.id !== stream.id &&
        other.id !== parent?.id &&
        !below.has(other.id) &&
        effectiveAttention !== "done",
    )
    .sort((a, b) => a.stream.title.localeCompare(b.stream.title));
  const move = (parentId: StreamId | null) => {
    dispatch.mutate({ type: "set_parent", streamIds: [stream.id], parentId });
  };
  const items: MenuEntry[] = [
    ...(parent === null
      ? []
      : [
          {
            label: "Move to the top level",
            onSelect: () => {
              move(null);
            },
          },
        ]),
    ...(candidates.length === 0
      ? []
      : [
          ...(parent === null ? [] : [{ type: "separator" as const }]),
          { type: "heading" as const, label: "Make this a sub-stream of" },
          ...candidates.map(({ stream: other }) => ({
            label: other.title,
            onSelect: () => {
              move(other.id);
            },
          })),
        ]),
  ];
  return (
    <div className="doc-props" role="group" aria-label="Stream properties">
      {movable && (
        <span className="doc-prop">
          <span className="doc-prop-key">Repository</span>
          <span className="doc-prop-value">
            <Menu
              variant="ghost"
              size="compact"
              disabled={dispatch.isPending}
              title="Change repository"
              label={repoLabel}
              items={[
                {
                  label: "No repository",
                  onSelect: () => {
                    dispatch.mutate({
                      type: "move_stream",
                      streamId: stream.id,
                      repositoryId: null,
                    });
                  },
                },
                ...(repositories.data ?? []).map(({ repository }) => ({
                  label: repositoryLabel(repository),
                  onSelect: () => {
                    dispatch.mutate({
                      type: "move_stream",
                      streamId: stream.id,
                      repositoryId: repository.id,
                    });
                  },
                })),
              ]}
            />
          </span>
        </span>
      )}
      <StreamKindProp detail={detail} dispatch={dispatch} />
      <WorkType key={stream.id} stream={stream} />
      <span className="doc-prop">
        <span className="doc-prop-key">Parent</span>
        {parent === null ? (
          <span className="doc-prop-value doc-prop-empty">
            <Menu
              variant="ghost"
              size="compact"
              disabled={dispatch.isPending || items.length === 0}
              title="Make this a sub-stream"
              label="None"
              items={items}
            />
          </span>
        ) : (
          <span className="doc-prop-parent">
            <Button
              variant="link"
              className="doc-prop-link"
              title={`Open ${parent.title}`}
              onClick={() => {
                onSelectStream(parent.id);
              }}
            >
              {parent.title}
            </Button>
            <Menu
              variant="ghost"
              size="compact"
              disabled={dispatch.isPending}
              title="Change parent"
              label="Change parent"
              icon={<PencilIcon />}
              items={items}
            />
          </span>
        )}
      </span>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </div>
  );
}
