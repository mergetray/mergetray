import {
  useCallback,
  useRef,
  type ClipboardEvent,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from "react";

import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamId } from "../bindings/StreamId";
import { AttachedFile } from "./AttachedFile";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { useComposerVoice } from "./composerVoice";
import { ImageIcon, MicrophoneIcon, PlusIcon, StopIcon } from "./Icons";
import { SessionOptions } from "./ApprovalPicker";
import type { SessionChoice } from "./useSessionDraft";
import { PromptInput } from "./PromptInput";
import { useAttachments } from "./useAttachments";
import { joinStreamMentions, splitStreamMentions } from "../lib/streamMention";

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
  // Streams named at the start show as chips before what's typed.
  const { mentions, rest } = splitStreamMentions(text);
  // Inside a panel that takes files (Dingus's), a drop anywhere on it is the composer's.
  const dropZone = useCallback(
    () => formRef.current?.closest("[data-file-drop]") ?? formRef.current,
    [],
  );
  const attachments = useAttachments({ streamId, setFiles, dropZone });
  const uploading = attachments.busy;
  const { paste } = attachments;
  const handlePaste = useCallback(
    (event: ClipboardEvent<HTMLTextAreaElement>) => {
      if (paste(event.clipboardData)) event.preventDefault();
    },
    [paste],
  );

  return (
    <>
      <form
        ref={formRef}
        className={attachments.dropTarget ? "composer drop-target" : "composer"}
        onSubmit={(event) => {
          event.preventDefault();
          if (!uploading) onSubmit();
        }}
      >
        <PromptInput
          streamId={streamId}
          suggestion={suggestion}
          provider={provider}
          onFile={(path) => {
            setFiles((current) => [...new Set([...current, path])]);
          }}
          onPaste={handlePaste}
          rows={2}
          autoGrow
          maxRows={8}
          chips={mentions.map(({ id, title }) => ({ key: id, label: title }))}
          onRemoveChip={(key) => {
            onTextChange(
              joinStreamMentions(
                mentions.filter(({ id }) => id !== key),
                rest,
              ),
            );
          }}
          value={rest}
          autoFocus={autoFocus}
          placeholder={placeholder}
          label={label}
          variant="ghost"
          onSubmit
          onChange={(next) => {
            onTextChange(joinStreamMentions(mentions, next));
          }}
        />
        {attachments.dropTarget && (
          <div className="composer-dropzone" role="status">
            <ImageIcon aria-hidden="true" />
            <span>Drop to attach</span>
          </div>
        )}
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
            loading={uploading}
            type="button"
            variant="ghost"
            size="standard"
            className="composer-attach"
            title="Attach files"
            aria-label="Attach files"
            disabled={uploading}
            onClick={attachments.pick}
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
                disabled={disabled || uploading || (text.trim() === "" && files.length === 0)}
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
                title={`Talk to ${voice.assistant}`}
                variant="solid"
                size="standard"
                loading={voice.active}
                disabled={voice.active}
                onClick={() => {
                  voice.onVoice(formRef.current?.getBoundingClientRect().height ?? null);
                }}
              >
                {!voice.active && <MicrophoneIcon aria-hidden="true" />}
                <span className="sr-only">Talk to {voice.assistant}</span>
              </Button>
            ) : (
              <Button
                type="submit"
                className="composer-send"
                title={`${action} (Enter)`}
                loading={submitting}
                variant="solid"
                size="standard"
                disabled={disabled || uploading || empty}
              >
                {!submitting && <span aria-hidden="true">↑</span>}
                <span className="sr-only">{action}</span>
              </Button>
            )}
          </div>
        </div>
      </form>
      {attachments.error !== null && <ErrorNotice error={attachments.error} />}
      {!hideHint && (
        <p className="composer-hint">
          {`/ commands · @ files · Enter to ${allowDefault ? "start" : "send"} · Shift+Enter for a new line`}
        </p>
      )}
    </>
  );
}
