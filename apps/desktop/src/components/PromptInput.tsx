import { usePromptFiles, usePromptCommands } from "../api/queries";
import { useEffect, useId, useLayoutEffect, useRef, useState, type SyntheticEvent } from "react";

import { apiErrorOf } from "../api";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamId } from "../bindings/StreamId";
import { completionToken, insertCompletion } from "../lib/promptCompletion";
import { ErrorNotice } from "./ErrorNotice";
import { CloseIcon } from "./Icons";
import { TextArea, type TextAreaProps } from "./TextArea";

/** A token before the text, such as a stream the message is about. */
export interface PromptChip {
  key: string;
  label: string;
}

interface PromptInputProps extends TextAreaProps {
  streamId: StreamId;
  provider: SessionProvider;
  onFile: (path: string) => void;
  suggestion?: { turnId: string; text: string } | undefined;
  /** Shown inline before the text, where Backspace at the start removes the last. */
  chips?: readonly PromptChip[];
  onRemoveChip?: (key: string) => void;
}

/** Native command catalogs and file references shared by both session composers. */
export function PromptInput({
  streamId,
  provider,
  onFile,
  suggestion,
  chips = [],
  onRemoveChip,
  value,
  onChange,
  ...props
}: PromptInputProps) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const chipRow = useRef<HTMLDivElement>(null);
  // The chips sit on the field's first line, which is indented to make room for them.
  const chipLayout = chips.map(({ key, label }) => `${key}:${label}`).join("\n");
  // The field re-measures its height when the indent changes, since its value doesn't.
  const [indent, setIndent] = useState(0);
  useLayoutEffect(() => {
    const input = ref.current;
    if (input === null) return;
    const place = () => {
      const row = chipRow.current;
      if (row === null) {
        input.style.textIndent = "";
        setIndent(0);
        return;
      }
      const style = getComputedStyle(input);
      const px = (value: string) => Number.parseFloat(value) || 0;
      const lineHeight = px(style.lineHeight);
      row.style.left = `${String(input.offsetLeft + px(style.borderLeftWidth) + px(style.paddingLeft))}px`;
      row.style.top = `${String(input.offsetTop + px(style.borderTopWidth) + px(style.paddingTop) + Math.max(0, (lineHeight - row.offsetHeight) / 2))}px`;
      // Room is left on the first line for a few words.
      row.style.maxWidth = `${String(Math.max(0, input.clientWidth - px(style.paddingLeft) - px(style.paddingRight) - 48))}px`;
      const next = row.offsetWidth + 4;
      input.style.textIndent = `${String(next)}px`;
      setIndent(next);
    };
    place();
    // A narrower field leaves the chips less room.
    const view = input.ownerDocument.defaultView;
    if (chipRow.current === null || typeof view?.ResizeObserver === "undefined") return;
    let width = input.clientWidth;
    const observer = new view.ResizeObserver(() => {
      if (input.clientWidth === width) return;
      width = input.clientWidth;
      place();
    });
    observer.observe(input);
    return () => {
      observer.disconnect();
    };
  }, [chipLayout]);
  const caret = useRef<number | null>(null);
  const selectedOption = useRef<HTMLLIElement>(null);
  const menuId = useId();
  const [selection, setSelection] = useState({ start: value.length, end: value.length });
  const [dismissedTurn, setDismissedTurn] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const [selected, setSelected] = useState(0);
  const token = dismissed ? null : completionToken(value, selection.start, selection.end);
  const search = token?.kind === "file" ? token.query : null;
  const [debouncedSearch, setDebouncedSearch] = useState(search);
  useEffect(() => {
    const timer = setTimeout(() => {
      setDebouncedSearch(search);
    }, 150);
    return () => {
      clearTimeout(timer);
    };
  }, [search]);
  const commands = usePromptCommands(streamId, provider, token?.kind === "command");
  const files = usePromptFiles(
    streamId,
    provider,
    debouncedSearch,
    search !== null && search === debouncedSearch,
  );
  const query = token?.kind === "command" ? commands : files;
  const options = query.isError
    ? []
    : token?.kind === "command"
      ? (commands.data ?? [])
          .filter((command) => command.name.toLowerCase().includes(token.query.toLowerCase()))
          .slice(0, 20)
          .map((command) => ({
            label: command.invocation,
            description: command.description,
            text: command.invocation,
            path: null,
          }))
      : search === debouncedSearch
        ? (files.data ?? []).map((file) => ({
            label: file.relativePath,
            description: "",
            text: `@${file.relativePath}`,
            path: file.path,
          }))
        : [];
  const index = Math.min(selected, Math.max(options.length - 1, 0));
  const open = token !== null;
  const ghost =
    value === "" && !open && suggestion?.turnId !== dismissedTurn ? suggestion : undefined;
  useLayoutEffect(() => {
    if (open) selectedOption.current?.scrollIntoView({ block: "nearest" });
  }, [index, open, options.length]);
  useLayoutEffect(() => {
    if (caret.current === null) return;
    ref.current?.focus();
    ref.current?.setSelectionRange(caret.current, caret.current);
    caret.current = null;
  }, [value]);
  const choose = (option: (typeof options)[number]) => {
    if (token === null) return;
    const inserted = insertCompletion(value, token.start, token.end, option.text);
    caret.current = inserted.caret;
    onChange(inserted.text);
    if (option.path !== null) onFile(option.path);
    setSelection({ start: inserted.caret, end: inserted.caret });
    setDismissed(true);
  };
  const trackSelection = (event: SyntheticEvent<HTMLTextAreaElement>) => {
    setSelection({
      start: event.currentTarget.selectionStart,
      end: event.currentTarget.selectionEnd,
    });
  };
  return (
    <div className="prompt-input">
      {chips.length > 0 && (
        <div ref={chipRow} className="composer-mentions">
          {chips.map((chip) => (
            <span key={chip.key} className="composer-mention" title={chip.label}>
              <span className="composer-mention-label">{chip.label}</span>
              {onRemoveChip !== undefined && (
                <button
                  type="button"
                  className="composer-mention-remove"
                  aria-label={`Remove ${chip.label}`}
                  onMouseDown={(event) => {
                    // Keep the cursor in the text.
                    event.preventDefault();
                  }}
                  onClick={() => {
                    onRemoveChip(chip.key);
                    ref.current?.focus();
                  }}
                >
                  <CloseIcon aria-hidden="true" />
                </button>
              )}
            </span>
          ))}
        </div>
      )}
      <TextArea
        {...props}
        value={value}
        {...(ghost ? { placeholder: ghost.text } : {})}
        aria-describedby={ghost ? `${menuId}-suggestion` : undefined}
        inputRef={ref}
        remeasureKey={indent}
        onChange={(next) => {
          onChange(next);
          if (suggestion) setDismissedTurn(suggestion.turnId);
          setDismissed(false);
          setSelected(0);
        }}
        onSelect={trackSelection}
        onInput={trackSelection}
        onBlur={() => {
          setDismissed(true);
        }}
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls={open && !query.isError ? menuId : undefined}
        aria-activedescendant={
          open && options.length > 0 ? `${menuId}-${String(index)}` : undefined
        }
        onKeyDown={(event) => {
          const last = chips.at(-1);
          if (
            last !== undefined &&
            onRemoveChip !== undefined &&
            event.key === "Backspace" &&
            !event.nativeEvent.isComposing &&
            !event.metaKey &&
            !event.ctrlKey &&
            !event.altKey &&
            event.currentTarget.selectionStart === 0 &&
            event.currentTarget.selectionEnd === 0
          ) {
            event.preventDefault();
            onRemoveChip(last.key);
            return;
          }
          if (
            ghost &&
            !event.nativeEvent.isComposing &&
            !event.metaKey &&
            !event.ctrlKey &&
            !event.altKey &&
            !event.shiftKey
          ) {
            // → accepts too, as in Claude Code. Handling it here may also stop
            // macOS WebKit from inserting the arrow's function-key glyph (U+F703),
            // the suspected (unconfirmed) source of the square in the composer.
            const accept = event.key === "Tab" || event.key === "ArrowRight";
            if (accept || event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              setDismissedTurn(ghost.turnId);
              if (accept) onChange(ghost.text);
              return;
            }
          }
          if (
            !open ||
            event.nativeEvent.isComposing ||
            event.metaKey ||
            event.ctrlKey ||
            event.altKey ||
            event.shiftKey
          )
            return;
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            setDismissed(true);
          }
          if (options.length === 0) {
            if (
              (event.key === "Enter" || event.key === "Tab") &&
              (query.isFetching || search !== debouncedSearch)
            )
              event.preventDefault();
            return;
          }
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            setSelected(
              (index + (event.key === "ArrowDown" ? 1 : options.length - 1)) % options.length,
            );
          }
          if (event.key === "Enter" || event.key === "Tab") {
            const option = options[index];
            if (option) {
              event.preventDefault();
              choose(option);
            }
          }
        }}
      />
      {ghost && (
        <p id={`${menuId}-suggestion`} className="composer-hint" aria-live="polite">
          Suggested follow-up · Tab or → to accept · Esc to dismiss
        </p>
      )}
      {open && (
        <div className="prompt-completions">
          {query.isError ? (
            <ErrorNotice error={apiErrorOf(query.error)} />
          ) : (
            <ul
              id={menuId}
              role="listbox"
              aria-label={token.kind === "command" ? "Commands" : "Files"}
            >
              {options.map((option, i) => (
                <li
                  key={option.path ?? option.text}
                  ref={i === index ? selectedOption : undefined}
                  id={`${menuId}-${String(i)}`}
                  role="option"
                  aria-selected={i === index}
                  onMouseDown={(event) => {
                    event.preventDefault();
                  }}
                  onClick={() => {
                    choose(option);
                  }}
                >
                  <span>{option.label}</span>
                  {option.description && <small>{option.description}</small>}
                </li>
              ))}
            </ul>
          )}
          {!query.isError && options.length === 0 && (
            <p>{query.isFetching || search !== debouncedSearch ? "Loading…" : "No matches"}</p>
          )}
        </div>
      )}
    </div>
  );
}
