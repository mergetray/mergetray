import { useState } from "react";

import { dateInputValue, hourOptions, localWake } from "../lib/format";
import { Button } from "./Button";
import { Field } from "./Field";
import { Modal } from "./Modal";
import { Select } from "./Select";
import { TextInput } from "./TextInput";

/** Snooze until a date and hour of your choosing, in local time. */
export function CustomSnoozeDialog({
  onClose,
  onSnooze,
}: {
  onClose: () => void;
  onSnooze: (until: number) => void;
}) {
  const [date, setDate] = useState(() => {
    const tomorrow = new Date();
    tomorrow.setDate(tomorrow.getDate() + 1);
    return dateInputValue(tomorrow.getTime());
  });
  const [hour, setHour] = useState("9");
  // Read the clock at mount and on each change, not during render.
  const [now, setNow] = useState(Date.now);
  const until = localWake(date, Number(hour));
  const inFuture = until !== null && until > now;
  const problem = until === null ? "Pick a date." : inFuture ? null : "Pick a time in the future.";
  const submit = () => {
    const current = Date.now();
    if (until !== null && until > current) onSnooze(until);
    // The time passed while the dialog was open: show why nothing happened.
    else setNow(current);
  };
  return (
    <Modal
      open
      title="Snooze until"
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="solid" size="large" disabled={!inFuture} onClick={submit}>
            Snooze
          </Button>
        </>
      }
    >
      <form
        className="flex gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field label="Date" {...(problem === null ? {} : { error: problem })}>
          <TextInput
            label="Date"
            type="date"
            value={date}
            min={dateInputValue(now)}
            autoFocus
            onChange={(value) => {
              setDate(value);
              setNow(Date.now());
            }}
            onSubmit={submit}
          />
        </Field>
        <Field label="Hour">
          <Select
            label="Hour"
            value={hour}
            onChange={(value) => {
              setHour(value);
              setNow(Date.now());
            }}
            options={hourOptions}
            fill
          />
        </Field>
      </form>
    </Modal>
  );
}
