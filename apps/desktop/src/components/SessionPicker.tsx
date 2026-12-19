import { Listbox, ListboxButton, ListboxOption } from "@headlessui/react";
import { Fragment, useRef, type KeyboardEvent } from "react";

import { ChevronIcon, CloseIcon, PlusIcon } from "./Icons";
import type { TabsStatusTone } from "./Tabs";
import { PickerMenu } from "./PickerMenu";
import { StatusSpinner } from "./StatusDot";

/** One session or terminal the picker can show. */
export interface PickerItem {
  value: string;
  label: string;
  /** Who runs it, shown under the title in the menu: "Claude Code", "Terminal". */
  detail: string;
  group: string;
  tone: TabsStatusTone | null;
  /** An agent is working on it: shows a spinner in place of the dot. */
  working?: boolean;
  /** Approvals waiting on you. */
  pending: number;
}

/** Something the picker's menu does besides showing an item. */
interface PickerCommand {
  value: string;
  label: string;
  disabled?: boolean;
}

interface SessionPickerProps {
  value: string;
  items: readonly PickerItem[];
  /** Shown when the value is none of the items, such as the new-session composer. */
  placeholder: string;
  commands: readonly PickerCommand[];
  onChange: (value: string) => void;
  /** What the items are, for the step buttons' labels: "session", "terminal". */
  noun: string;
  /** The values ‹ › step through and the count counts; all the items when omitted. */
  stepValues?: readonly string[];
  /** Ends an item from its menu row; rows get an End button only when this returns a handler. */
  endOf?: (item: PickerItem) => (() => void) | null;
}

const TONE: Record<TabsStatusTone, string> = {
  active: "var(--active)",
  attention: "var(--needs-you)",
  done: "var(--done)",
  muted: "var(--snoozed)",
  danger: "var(--danger)",
};

/** The item one step from the open one, wrapping; null when there's nowhere to go. */
export function stepPicker(values: readonly string[], value: string, by: 1 | -1): string | null {
  const index = values.indexOf(value);
  const from = index === -1 ? (by === 1 ? -1 : 0) : index;
  const next = values[(from + by + values.length) % values.length];
  return next === undefined || next === value ? null : next;
}

/**
 * The stream's sessions and terminals as one picker in the Sessions header:
 * the open one, its place among the others, and a step to the previous or
 * next. Its menu lists the commands, then the items by state.
 */
export function SessionPicker({
  value,
  items,
  placeholder,
  commands,
  onChange,
  noun,
  stepValues,
  endOf,
}: SessionPickerProps) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLElement>(null);
  const current = items.find((item) => item.value === value);
  const steps = stepValues ?? items.map((item) => item.value);
  const index = steps.indexOf(value);
  const step = (by: 1 | -1) => {
    const next = stepPicker(steps, value, by);
    if (next !== null) onChange(next);
  };
  const canStep = steps.length > 1 || (steps.length === 1 && index === -1);
  // The rows that can be ended, by value. Their End button is for the pointer;
  // the keyboard ends the focused row with ⌫ or Delete, since Headless UI keeps
  // focus on the listbox and the button can't take it.
  const ends = new Map<string, () => void>();
  for (const item of items) {
    const end = endOf?.(item) ?? null;
    if (end !== null) ends.set(item.value, end);
  }
  const endFocused = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Backspace" && event.key !== "Delete") return;
    if (event.altKey || event.ctrlKey || event.shiftKey) return;
    const row = event.currentTarget.querySelector<HTMLElement>("[role='option'][data-focus]");
    const end = ends.get(row?.dataset["pickerValue"] ?? "");
    if (end === undefined) return;
    event.preventDefault();
    end();
  };

  return (
    <div className="session-picker">
      <Listbox value={value} onChange={onChange}>
        {({ open }) => (
          <>
            <ListboxButton ref={buttonRef} className="session-picker-button">
              {current === undefined ? (
                <PlusIcon className="session-picker-plus" />
              ) : (
                <Dot tone={current.tone} working={current.working ?? false} />
              )}
              <span className="session-picker-title">
                {current === undefined ? placeholder : current.label}
              </span>
              {current !== undefined && current.pending > 0 && (
                <span className="session-picker-pending" title="Approvals waiting">
                  <span aria-hidden />
                  {current.pending}
                </span>
              )}
              {index !== -1 && (
                <span className="session-picker-count">
                  {index + 1} / {steps.length}
                </span>
              )}
              <ChevronIcon className="session-picker-chevron" />
            </ListboxButton>
            <PickerMenu
              buttonRef={buttonRef}
              panelRef={panelRef}
              open={open}
              onKeyDown={endFocused}
            >
              {commands.map((command) => (
                <ListboxOption
                  key={command.value}
                  value={command.value}
                  disabled={command.disabled ?? false}
                  className="session-picker-option session-picker-command"
                >
                  {command.label}
                </ListboxOption>
              ))}
              {commands.length > 0 && items.length > 0 && (
                <div role="separator" className="session-picker-separator" />
              )}
              {items.map((item, at) => {
                const end = ends.get(item.value);
                return (
                  <Fragment key={item.value}>
                    {item.group !== items[at - 1]?.group && (
                      <div role="presentation" className="session-picker-group">
                        {item.group}
                      </div>
                    )}
                    <ListboxOption
                      value={item.value}
                      className="session-picker-option"
                      data-picker-value={item.value}
                      aria-keyshortcuts={end === undefined ? undefined : "Backspace Delete"}
                    >
                      <Dot tone={item.tone} working={item.working ?? false} />
                      <span className="session-picker-option-text">
                        <span className="session-picker-option-title">{item.label}</span>
                        <span className="session-picker-option-detail">{item.detail}</span>
                      </span>
                      {item.pending > 0 && (
                        <span className="session-picker-pending">
                          <span aria-hidden />
                          {item.pending}
                        </span>
                      )}
                      {end !== undefined && (
                        // Not announced as part of the option or reachable by Tab:
                        // keyboard and assistive tech use the row's ⌫ shortcut.
                        <button
                          type="button"
                          className="session-picker-end"
                          title={`End this ${noun} (⌫)`}
                          aria-hidden
                          tabIndex={-1}
                          onPointerDown={(event) => {
                            event.stopPropagation();
                          }}
                          onMouseDown={(event) => {
                            event.stopPropagation();
                          }}
                          onClick={(event) => {
                            event.preventDefault();
                            event.stopPropagation();
                            end();
                          }}
                        >
                          <CloseIcon />
                          End
                        </button>
                      )}
                    </ListboxOption>
                  </Fragment>
                );
              })}
            </PickerMenu>
          </>
        )}
      </Listbox>
      <span className="session-picker-step">
        <button
          type="button"
          aria-label={`Previous ${noun}`}
          title={`Previous ${noun}`}
          disabled={!canStep}
          onClick={() => {
            step(-1);
          }}
        >
          <ChevronIcon className="rotate-180" />
        </button>
        <button
          type="button"
          aria-label={`Next ${noun}`}
          title={`Next ${noun}`}
          disabled={!canStep}
          onClick={() => {
            step(1);
          }}
        >
          <ChevronIcon />
        </button>
      </span>
    </div>
  );
}

function Dot({ tone, working }: { tone: TabsStatusTone | null; working: boolean }) {
  // A fixed-width slot keeps titles still and aligned whether it holds the spinner or the dot.
  return (
    <span className="session-picker-status">
      {working ? (
        <StatusSpinner label="Working" />
      ) : (
        <span
          className="session-picker-dot"
          style={{ background: tone === null ? "var(--text-faint)" : TONE[tone] }}
        />
      )}
    </span>
  );
}
