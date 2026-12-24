import { useDispatch, useStreamKindSaving } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { STREAM_KIND_OPTIONS, streamKindLabel } from "../lib/streamKind";
import { Menu } from "./Menu";
import { useIssueUnavailable } from "./useIssueUnavailable";

/**
 * The stream's Type: Delivery builds, Issue plans. The new-session composer
 * offers the same choice and reads the same field, so the two always agree.
 */
export function StreamKindProp({
  detail,
  dispatch,
}: {
  detail: StreamDetail;
  dispatch: ReturnType<typeof useDispatch>;
}) {
  const { stream } = detail.summary;
  const unavailable = useIssueUnavailable(detail);
  const saving = useStreamKindSaving(stream.id);
  return (
    <span className="doc-prop">
      <span className="doc-prop-key">Type</span>
      <span className="doc-prop-value">
        <Menu
          variant="ghost"
          size="compact"
          disabled={dispatch.isPending || saving}
          title="Change type"
          label={streamKindLabel(stream.kind)}
          items={STREAM_KIND_OPTIONS.map(({ value, label, description }) => {
            const blocked = value === "issue" ? unavailable : null;
            return {
              label,
              description: blocked ?? description,
              disabled: blocked !== null,
              onSelect: () => {
                if (value !== stream.kind)
                  dispatch.mutate({ type: "set_stream_kind", streamId: stream.id, kind: value });
              },
            };
          })}
        />
      </span>
    </span>
  );
}
