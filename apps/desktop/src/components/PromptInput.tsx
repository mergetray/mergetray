import { usePromptFiles, usePromptCommands } from "../api/queries";
import { useEffect, useId, useLayoutEffect, useRef, useState, type SyntheticEvent } from "react";

import { apiErrorOf } from "../api";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamId } from "../bindings/StreamId";
import { completionToken, insertCompletion } from "../lib/promptCompletion";
import { ErrorNotice } from "./ErrorNotice";
import { TextArea, type TextAreaProps } from "./TextArea";

interface PromptInputProps extends TextAreaProps {
  streamId: StreamId;
  provider: SessionProvider;
  onFile: (path: string) => void;
  suggestion?: { turnId: string; text: string } | undefined;
}

/** Native command catalogs and file references shared by both session composers. */
export function PromptInput({
  streamId,
  provider,
  onFile,
  suggestion,
  value,
  onChange,
  ...props
}: PromptInputProps) {
  const ref = useRef<HTMLTextAreaElement>(null);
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
      <TextArea
        {...props}
        value={value}
        {...(ghost ? { placeholder: ghost.text } : {})}
        aria-describedby={ghost ? `${menuId}-suggestion` : undefined}
        inputRef={ref}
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
