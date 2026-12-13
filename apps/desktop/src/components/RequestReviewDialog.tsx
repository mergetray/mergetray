import { useState } from "react";

import { apiErrorOf } from "../api";
import { useReviewers, useDispatch } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";
import { Spinner } from "./Spinner";

/** Picks people from the repository to ask for a review of the stream's pull request. */
export function RequestReviewDialog({
  streamId,
  number,
  onClose,
}: {
  streamId: StreamId;
  number: number;
  onClose: () => void;
}) {
  const reviewers = useReviewers(streamId);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const dispatch = useDispatch();
  const request = () => {
    dispatch.mutate(
      { type: "request_review", streamId, number, reviewers: [...chosen] },
      { onSuccess: onClose },
    );
  };

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title={`Request a review of #${number}`}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            size="large"
            disabled={chosen.size === 0 || dispatch.isPending}
            onClick={request}
          >
            {dispatch.isPending ? "Requesting…" : "Request review"}
          </Button>
        </>
      }
    >
      {reviewers.isPending ? (
        <span className="flex items-center gap-2 text-[var(--text-muted)]">
          <Spinner size="compact" label="Loading reviewers" /> Loading people in the repository…
        </span>
      ) : reviewers.isError ? (
        <ErrorNotice error={apiErrorOf(reviewers.error)} />
      ) : reviewers.data.length === 0 ? (
        <p className="text-[var(--text-muted)]">Nobody else in this repository can review it.</p>
      ) : (
        <div className="flex flex-col gap-2">
          {reviewers.data.map((login) => (
            <Checkbox
              key={login}
              label={`@${login}`}
              checked={chosen.has(login)}
              onChange={(checked) => {
                const next = new Set(chosen);
                if (checked) next.add(login);
                else next.delete(login);
                setChosen(next);
              }}
            />
          ))}
        </div>
      )}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}
