import { useMutation } from "@tanstack/react-query";
import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from "react";

import { apiErrorOf, backend } from "../api";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamId } from "../bindings/StreamId";
import { AttachedFile } from "./AttachedFile";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { useComposerVoice } from "./composerVoice";
import { MicrophoneIcon, PlusIcon, StopIcon } from "./Icons";
import { SessionOptions } from "./ApprovalPicker";
import type { SessionChoice } from "./useSessionDraft";
import { PromptInput } from "./PromptInput";

interface SessionComposerProps {
  streamId: StreamId;
  suggestion?: { turnId: string; text: string } | undefined;
  provider: SessionProvider;
  text: string;
  onTextChange: (text: string) => void;
  files: string[];
  setFiles: Dispatch<SetStateAction<string[]>>;
  choice: SessionChoice;
  observation?: boolean;
  approvalHint?: string | undefined;
  onChoiceChange: (choice: SessionChoice) => void;
  onSubmit: () => void;
  onQueue?: (() => void) | undefined;
  placeholder: string;
  label: string;
  action: string;
  disabled: boolean;
  submitting?: boolean;
  interrupting?: boolean;
  allowDefault: boolean;
  hideOptions?: boolean;
  hideHint?: boolean;
  modelDisabled?: boolean;
  autoFocus?: boolean;
  toolbar?: ReactNode;
  onInterrupt?: (() => void) | undefined;
  interruptDisabled?: boolean;
}

export function SessionComposer({
  streamId,
  suggestion,
  provider,
  text,
  onTextChange,
  files,
  setFiles,
  choice,
  observation = false,
  approvalHint,
  onChoiceChange,
  onSubmit,
  onQueue,
  placeholder,
  label,
  action,
  disabled,
  submitting = false,
  interrupting = false,
  allowDefault,
  hideOptions = false,
  hideHint = false,
  modelDisabled = false,
  autoFocus = false,
  toolbar,
  onInterrupt,
  interruptDisabled = false,
}: SessionComposerProps) {
  const formRef = useRef<HTMLFormElement>(null);
  const voice = useComposerVoice();
  const empty = text.trim() === "" && files.length === 0;
  const setFilesRef = useRef(setFiles);
  useEffect(() => {
    setFilesRef.current = setFiles;
  }, [setFiles]);
  const [dropTarget, setDropTarget] = useState(false);
  const pickFiles = useMutation({
    mutationFn: () => backend.pickFiles(),
    onSuccess: (selected) => {
      if (selected) setFilesRef.current((current) => [...new Set([...current, ...selected])]);
    },
  });
  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | null = null;
    void backend
      .onFileDrag((event) => {
        const box = formRef.current?.getBoundingClientRect();
        const within =
          box !== undefined &&
          event.type !== "leave" &&
          event.x >= box.left &&
          event.x <= box.right &&
          event.y >= box.top &&
          event.y <= box.bottom;
        setDropTarget(event.type === "over" && within);
        if (event.type === "drop" && within) {
          setFilesRef.current((current) => [...new Set([...current, ...event.paths])]);
        }
      })
      .then((unsubscribe) => {
        if (disposed) unsubscribe();
        else stop = unsubscribe;
      });
    return () => {
      disposed = true;
      stop?.();
    };
  }, []);

  return (
    <>
      <form
        ref={formRef}
        className={dropTarget ? "composer drop-target" : "composer"}
        onSubmit={(event) => {
          event.preventDefault();
          onSubmit();
        }}
      >
        <PromptInput
          streamId={streamId}
          suggestion={suggestion}
          provider={provider}
          onFile={(path) => {
            setFiles((current) => [...new Set([...current, path])]);
          }}
          rows={2}
          autoGrow
          maxRows={8}
          value={text}
          autoFocus={autoFocus}
          placeholder={placeholder}
          label={label}
          variant="ghost"
          onSubmit
          onChange={onTextChange}
        />
        {files.length > 0 && (
          <div className="session-files">
            {files.map((file) => (
              <AttachedFile
                key={file}
                streamId={streamId}
                path={file}
                onRemove={() => {
                  setFiles((current) => current.filter((path) => path !== file));
                }}
              />
            ))}
          </div>
        )}
        {approvalHint && <p className="text-xs text-[var(--text-muted)]">{approvalHint}</p>}
        <div className="composer-toolbar">
          <Button
            loading={pickFiles.isPending}
            type="button"
            variant="ghost"
            size="standard"
            className="composer-attach"
            title="Attach files"
            aria-label="Attach files"
            disabled={pickFiles.isPending}
            onClick={() => {
              pickFiles.mutate();
            }}
          >
            <PlusIcon />
          </Button>
          <div className="composer-pickers">
            {toolbar}
            {!hideOptions && (
              <SessionOptions
                provider={provider}
                choice={choice}
                onChange={onChoiceChange}
                allowDefault={allowDefault}
                observation={observation}
                disabled={modelDisabled || disabled}
              />
            )}
          </div>
          <div className="composer-actions">
            {onQueue && (
              <Button
                type="button"
                className="composer-queue"
                title="Queue for next turn"
                variant="ghost"
                size="standard"
                disabled={disabled || (text.trim() === "" && files.length === 0)}
                onClick={onQueue}
              >
                Queue
              </Button>
            )}
            {onInterrupt && (
              <IconButton
                variant="outline"
                size="standard"
                className="composer-stop"
                label="Stop session"
                loading={interrupting}
                disabled={interruptDisabled}
                onClick={onInterrupt}
              >
                <StopIcon />
              </IconButton>
            )}
            {voice !== null && empty && !submitting ? (
              // With nothing typed, the mic is the main button; once there's text, Send is.
              <Button
                type="button"
                className="composer-send composer-mic"
                title="Talk to Dingus"
                variant="solid"
                size="standard"
                loading={voice.active}
                disabled={voice.active}
                onClick={() => {
                  voice.onVoice(formRef.current?.getBoundingClientRect().height ?? null);
                }}
              >
                {!voice.active && <MicrophoneIcon aria-hidden="true" />}
                <span className="sr-only">Talk to Dingus</span>
              </Button>
            ) : (
              <Button
                type="submit"
                className="composer-send"
                title={`${action} (Enter)`}
                loading={submitting}
                variant="solid"
                size="standard"
                disabled={disabled || empty}
              >
                {!submitting && <span aria-hidden="true">↑</span>}
                <span className="sr-only">{action}</span>
              </Button>
            )}
          </div>
        </div>
      </form>
      {pickFiles.isError && <ErrorNotice error={apiErrorOf(pickFiles.error)} />}
      {!hideHint && (
        <p className="composer-hint">
          {`/ commands · @ files · Enter to ${allowDefault ? "start" : "send"} · Shift+Enter for a new line`}
        </p>
      )}
    </>
  );
}
