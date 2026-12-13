import { TextInput } from "./TextInput";
import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamId } from "../bindings/StreamId";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";

/**
 * The stream's sub-streams, under its doc: each runs as its own stream, with
 * its own branch and sessions. Lists the direct ones and adds new ones.
 */
export function SubStreams({
  detail,
  onSelectStream,
}: {
  detail: StreamDetail;
  onSelectStream: (id: StreamId) => void;
}) {
  const { stream, status } = detail.summary;
  const dispatch = useDispatch();
  const [title, setTitle] = useState("");
  const children = detail.descendants.filter((item) => item.depth === 1);
  const { work, delivery } = status.descendants;
  const add = () => {
    const name = title.trim();
    if (name === "") return;
    dispatch.mutate(
      {
        type: "create_stream",
        title: name,
        intent: "",
        repositoryId: stream.repositoryId,
        parentId: stream.id,
        source: null,
        localCheckout: false,
      },
      {
        onSuccess: () => {
          setTitle("");
        },
      },
    );
  };
  return (
    <section className="sub-streams" aria-labelledby="sub-streams-title">
      <h2 className="sub-streams-title" id="sub-streams-title">
        Sub-streams
        <span className="sub-streams-note">
          {children.length === 0
            ? "Optional — each runs as its own stream"
            : `${String(work.done)} of ${String(work.total)} done · ${String(delivery.done)} PR${delivery.done === 1 ? "" : "s"} merged`}
        </span>
      </h2>
      <div className={children.length === 0 ? "subs" : "subs subs-has"}>
        {children.map(({ summary, pullRequest }) => (
          <button
            key={summary.stream.id}
            type="button"
            className="sub-row"
            onClick={() => {
              onSelectStream(summary.stream.id);
            }}
          >
            <span
              className={`sub-dot sub-dot-${summary.status.lifecycle.state === "done" ? "done" : summary.status.group}`}
              aria-hidden="true"
            />
            <span className="sub-row-title">{summary.stream.title}</span>
            {pullRequest !== null && (
              <span className="sub-row-pr">#{pullRequest.snapshot.number}</span>
            )}
            <span className="sub-row-next">{summary.readiness.nextAction}</span>
          </button>
        ))}
        <form
          className="sub-add"
          onSubmit={(event) => {
            event.preventDefault();
            add();
          }}
        >
          <TextInput
            className="sub-add-input"
            variant="ghost"
            fill={false}
            label="New sub-stream"
            placeholder="Add a sub-stream…"
            autoComplete="off"
            value={title}
            onChange={(value) => {
              setTitle(value);
              dispatch.reset();
            }}
          />
          <Button
            type="submit"
            variant="outline"
            size="large"
            disabled={title.trim() === ""}
            loading={dispatch.isPending}
          >
            Add
          </Button>
        </form>
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </section>
  );
}
