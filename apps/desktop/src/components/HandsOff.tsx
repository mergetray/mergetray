import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { HandsOffScore } from "../bindings/HandsOffScore";
import type { Suggestion } from "../bindings/Suggestion";
import { CUTS, levelLabel, marbling } from "../lib/metrics";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";

type StepSuggestion = Extract<Suggestion, { kind: "step" }>;

// ---- suggestions ------------------------------------------------------------

/** What the person keeps doing by hand that could run by itself. */
export function Suggestions({
  suggestions,
  onOpenApprovals,
}: {
  suggestions: Suggestion[];
  onOpenApprovals: () => void;
}) {
  const [accepting, setAccepting] = useState<StepSuggestion | null>(null);
  const dismiss = useDispatch();
  return (
    <section className="metrics-card">
      <h2>Could run by itself</h2>
      <p className="text-[var(--text-muted)]">What you kept doing by hand in the last 30 days.</p>
      {dismiss.isError && <ErrorNotice error={apiErrorOf(dismiss.error)} />}
      {suggestions.length === 0 ? (
        <p className="text-[var(--text-muted)]">Nothing to hand over right now.</p>
      ) : (
        <ul className="hands-off-suggestions">
          {suggestions.map((suggestion) => (
            <li key={suggestion.id}>
              <div className="hands-off-suggestion">
                <Evidence suggestion={suggestion} />
              </div>
              <div className="hands-off-buttons">
                <Button
                  onClick={() => {
                    if (suggestion.kind === "step") setAccepting(suggestion);
                    else onOpenApprovals();
                  }}
                >
                  {suggestion.kind === "step" ? "Make automatic…" : "Approval settings"}
                </Button>
                <Button
                  variant="ghost"
                  disabled={dismiss.isPending}
                  title="Don’t suggest this again"
                  onClick={() => {
                    dismiss.mutate({ type: "dismiss_suggestion", suggestionId: suggestion.id });
                  }}
                >
                  Dismiss
                </Button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {accepting && (
        <AcceptDialog
          suggestion={accepting}
          onClose={() => {
            setAccepting(null);
          }}
        />
      )}
    </section>
  );
}

function Evidence({ suggestion }: { suggestion: Suggestion }) {
  if (suggestion.kind === "step") {
    return (
      <>
        <p>
          You started <strong>{suggestion.label}</strong> yourself in {suggestion.byHand} of{" "}
          {suggestion.streams} streams
          {suggestion.repository !== null && <> in {suggestion.repository}</>}.
        </p>
        <p className="text-[var(--text-muted)]">Let the workflow start it?</p>
      </>
    );
  }
  return (
    <>
      <p>
        You approved <code>{suggestion.command}</code> {suggestion.approvals} times in{" "}
        {suggestion.sessions} sessions and never declined.
      </p>
      <p className="text-[var(--text-muted)]">
        An agent’s approval setting covers far more than this command.
      </p>
    </>
  );
}

/** Everything that will change, before it does. */
function AcceptDialog({
  suggestion,
  onClose,
}: {
  suggestion: StepSuggestion;
  onClose: () => void;
}) {
  const dispatch = useDispatch();
  return (
    <Modal
      open
      title={`Make ${suggestion.label} automatic`}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            size="large"
            loading={dispatch.isPending}
            onClick={() => {
              dispatch.mutate(suggestion.accept, { onSuccess: onClose });
            }}
          >
            Make automatic
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        <ul className="hands-off-effects">
          {suggestion.effects.map((effect) => (
            <li key={effect}>{effect}</li>
          ))}
        </ul>
        <p className="text-[var(--text-muted)]">Streams you already have don’t change.</p>
      </div>
    </Modal>
  );
}

// ---- score, cut, and marbling bar -------------------------------------------

/** Of the steps that could run on their own, how many did. */
export function Score({ handsOff }: { handsOff: HandsOffScore }) {
  const { score, automatic, byHand, minimum } = handsOff;
  const steps = automatic + byHand;
  const cut = CUTS.find((entry) => entry.cut === handsOff.cut);
  const level = levelLabel(handsOff);
  const fills = marbling(score ?? 0);
  return (
    <section className="metrics-card">
      <h2>Hands-off score</h2>
      <p className="text-[var(--text-muted)]">
        Of the workflow steps that could run on their own, how many did. Prompting and reviewing
        never count against you.
      </p>
      <div className="meat-summary">
        {score === null || !cut ? (
          <div className="meat-fact">
            <strong className="meat-empty">Mostly hands-on work</strong>
            <span>
              {steps} of the {minimum} steps a score needs
            </span>
          </div>
        ) : (
          <>
            <div className="meat-fact">
              <strong className="meat-score">
                {score} <span className="meat-cut">{cut.name}</span>
              </strong>
              <span>
                {automatic} of {steps} steps ran on their own
              </span>
            </div>
            {level !== null && (
              <div className="meat-fact">
                <strong>{level}</strong>
                <span>marbling, out of 12</span>
              </div>
            )}
          </>
        )}
      </div>
      <div
        className="meat-bar"
        role="img"
        aria-label={
          score === null || !cut ? "No score yet" : `${String(score)} out of 100: ${cut.name}`
        }
      >
        {CUTS.map((entry, index) => (
          <div key={entry.cut} className="meat-bar-cut">
            <div className="meat-bar-track">
              <div
                className={`meat-bar-fill meat-heat-${String(index + 1)}`}
                style={{ width: `${String((fills[index] ?? 0) * 100)}%` }}
              />
            </div>
            <span className={entry.cut === handsOff.cut ? "meat-bar-current" : undefined}>
              {entry.name} <span className="meat-bar-range">{entry.range}</span>
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}
