import { useMutation } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ClipboardEvent,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch, useStreamDevice } from "../api/queries";
import type { ApiError } from "../bindings/ApiError";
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

const MAX_UPLOAD_BYTES = 10 * 1024 * 1024;

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let offset = 0; offset < bytes.length; offset += chunk) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + chunk));
  }
  return btoa(binary);
}

function pastedFileName(file: File): string {
  const trimmed = file.name.trim();
  if (trimmed !== "") return trimmed;
  switch (file.type) {
    case "image/png":
      return "pasted-image.png";
    case "image/jpeg":
      return "pasted-image.jpg";
    case "image/gif":
      return "pasted-image.gif";
    case "image/webp":
      return "pasted-image.webp";
    default:
      return "pasted-file";
  }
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
  const deviceId = useStreamDevice(streamId);
  const uploadAttachment = useDispatch(undefined, { quiet: true });
  const { mutateAsync: uploadAttachmentAsync } = uploadAttachment;
  const setFilesRef = useRef(setFiles);
  const streamIdRef = useRef(streamId);
  const mountedRef = useRef(true);
  useEffect(() => {
    setFilesRef.current = setFiles;
  }, [setFiles]);
  useEffect(() => {
    streamIdRef.current = streamId;
  }, [streamId]);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const [dropTarget, setDropTarget] = useState(false);
  const [uploadingCount, setUploadingCount] = useState(0);
  const [attachError, setAttachError] = useState<ApiError | null>(null);

  const attachPaths = useCallback(
    async (paths: readonly string[]) => {
      if (paths.length === 0) return;
      setAttachError(null);
      if (deviceId === undefined) {
        setFilesRef.current((current) => [...new Set([...current, ...paths])]);
        return;
      }
      const targetStreamId = streamId;
      const targetDeviceId = deviceId;
      setUploadingCount((count) => count + 1);
      try {
        for (const path of paths) {
          const uploaded = await backend.uploadStreamFile(targetStreamId, path, targetDeviceId);
          if (!mountedRef.current || streamIdRef.current !== targetStreamId) return;
          setFilesRef.current((current) => [...new Set([...current, uploaded])]);
        }
      } catch (error) {
        if (mountedRef.current && streamIdRef.current === targetStreamId) {
          setAttachError(apiErrorOf(error));
        }
      } finally {
        if (mountedRef.current) setUploadingCount((count) => Math.max(0, count - 1));
      }
    },
    [deviceId, streamId],
  );

  const attachClipboardFiles = useCallback(
    async (pastedFiles: readonly File[]) => {
      if (pastedFiles.length === 0) return;
      setAttachError(null);
      const targetStreamId = streamId;
      setUploadingCount((count) => count + 1);
      try {
        for (const file of pastedFiles) {
          if (file.size > MAX_UPLOAD_BYTES) {
            throw new Error("Uploaded files can be at most 10 MB.");
          }
          const dataBase64 = bytesToBase64(new Uint8Array(await file.arrayBuffer()));
          const outcome = await uploadAttachmentAsync({
            type: "upload_stream_file",
            streamId: targetStreamId,
            fileName: pastedFileName(file),
            dataBase64,
          });
          if (!mountedRef.current || streamIdRef.current !== targetStreamId) return;
          if (outcome.type === "stream_file_uploaded") {
            setFilesRef.current((current) => [...new Set([...current, outcome.path])]);
          }
        }
      } catch (error) {
        if (mountedRef.current && streamIdRef.current === targetStreamId) {
          setAttachError(apiErrorOf(error));
        }
      } finally {
        if (mountedRef.current) setUploadingCount((count) => Math.max(0, count - 1));
      }
    },
    [streamId, uploadAttachmentAsync],
  );

  const attachPathsRef = useRef(attachPaths);
  useEffect(() => {
    attachPathsRef.current = attachPaths;
  }, [attachPaths]);

  const pickFiles = useMutation({
    mutationFn: () => backend.pickFiles(),
    onMutate: () => {
      setAttachError(null);
    },
    onSuccess: (selected) => {
      if (selected && selected.length > 0) void attachPathsRef.current(selected);
    },
    onError: (error) => {
      setAttachError(apiErrorOf(error));
    },
  });

  const handlePaste = useCallback(
    (event: ClipboardEvent<HTMLTextAreaElement>) => {
      const data = event.clipboardData;
      const pastedFiles = [...data.files];
      if (pastedFiles.length === 0 && !data.types.includes("Files")) return;
      event.preventDefault();
      void backend
        .clipboardFilePaths()
        .catch(() => [])
        .then((paths) => {
          if (paths.length > 0) {
            void attachPaths(paths);
          } else if (pastedFiles.length > 0) {
            void attachClipboardFiles(pastedFiles);
          }
        });
    },
    [attachClipboardFiles, attachPaths],
  );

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
          void attachPathsRef.current(event.paths);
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

  const uploading = uploadingCount > 0;

  return (
    <>
      <form
        ref={formRef}
        className={dropTarget ? "composer drop-target" : "composer"}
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
            loading={pickFiles.isPending || uploading}
            type="button"
            variant="ghost"
            size="standard"
            className="composer-attach"
            title="Attach files"
            aria-label="Attach files"
            disabled={pickFiles.isPending || uploading}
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
                disabled={disabled || uploading || empty}
              >
                {!submitting && <span aria-hidden="true">↑</span>}
                <span className="sr-only">{action}</span>
              </Button>
            )}
          </div>
        </div>
      </form>
      {attachError !== null && <ErrorNotice error={attachError} />}
      {!hideHint && (
        <p className="composer-hint">
          {`/ commands · @ files · Enter to ${allowDefault ? "start" : "send"} · Shift+Enter for a new line`}
        </p>
      )}
    </>
  );
}
