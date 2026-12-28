/**
 * Attaching files to an unsent message: picking them, pasting them, and dropping them on
 * a target, uploading each to the stream's host. Shared by the composer and the voice bar.
 */
import { useMutation } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch, useStreamDevice } from "../api/queries";
import type { ApiError } from "../bindings/ApiError";
import type { StreamId } from "../bindings/StreamId";
import { fileDropOn } from "../lib/fileDropTarget";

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

const untracked = <T>(work: Promise<T>): Promise<T> => work;

export interface Attachments {
  /** Opens the file picker. */
  pick: () => void;
  /** A pick or upload is under way. */
  busy: boolean;
  /** Attaches the files in a paste. Returns whether it had any, so the caller can stop the
   *  paste going in as text. */
  paste: (data: DataTransfer) => boolean;
  /** Files are being dragged over the drop zone. */
  dropTarget: boolean;
  error: ApiError | null;
}

export function useAttachments({
  streamId,
  setFiles,
  dropZone,
  track = untracked,
}: {
  /** Where files upload to; null while there's nowhere yet, which attaches nothing. */
  streamId: StreamId | null;
  setFiles: Dispatch<SetStateAction<string[]>>;
  /** Where dropped files land, read as files are dragged. */
  dropZone: () => Element | null;
  /** Wraps each pick, paste, and drop, from start to its last upload. */
  track?: <T>(work: Promise<T>) => Promise<T>;
}): Attachments {
  const deviceId = useStreamDevice(streamId);
  const { mutateAsync: uploadAttachmentAsync } = useDispatch(undefined, { quiet: true });
  const setFilesRef = useRef(setFiles);
  const streamIdRef = useRef(streamId);
  const trackRef = useRef(track);
  const dropZoneRef = useRef(dropZone);
  const mountedRef = useRef(true);
  useEffect(() => {
    setFilesRef.current = setFiles;
  }, [setFiles]);
  useEffect(() => {
    streamIdRef.current = streamId;
  }, [streamId]);
  useEffect(() => {
    trackRef.current = track;
  }, [track]);
  useEffect(() => {
    dropZoneRef.current = dropZone;
  }, [dropZone]);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const [dropTarget, setDropTarget] = useState(false);
  const [uploadingCount, setUploadingCount] = useState(0);
  const [error, setError] = useState<ApiError | null>(null);

  const attachPaths = useCallback(
    async (paths: readonly string[]) => {
      if (paths.length === 0 || streamId === null) return;
      setError(null);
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
      } catch (failure) {
        if (mountedRef.current && streamIdRef.current === targetStreamId) {
          setError(apiErrorOf(failure));
        }
      } finally {
        if (mountedRef.current) setUploadingCount((count) => Math.max(0, count - 1));
      }
    },
    [deviceId, streamId],
  );

  const attachClipboardFiles = useCallback(
    async (pastedFiles: readonly File[]) => {
      if (pastedFiles.length === 0 || streamId === null) return;
      setError(null);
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
      } catch (failure) {
        if (mountedRef.current && streamIdRef.current === targetStreamId) {
          setError(apiErrorOf(failure));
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

  // The upload is part of the pick, so whoever tracks it sees both.
  const picking = useMutation({
    mutationFn: () =>
      trackRef.current(
        backend.pickFiles().then(async (selected) => {
          if (selected && selected.length > 0) await attachPathsRef.current(selected);
        }),
      ),
    onMutate: () => {
      setError(null);
    },
    onError: (failure) => {
      setError(apiErrorOf(failure));
    },
  });
  const { mutate: pickMutate } = picking;
  const pick = useCallback(() => {
    pickMutate();
  }, [pickMutate]);

  const paste = useCallback(
    (data: DataTransfer): boolean => {
      const pastedFiles = [...data.files];
      if (streamId === null) return false;
      if (pastedFiles.length === 0 && !data.types.includes("Files")) return false;
      void trackRef.current(
        backend
          .clipboardFilePaths()
          .catch(() => [])
          .then((paths) =>
            paths.length > 0 ? attachPaths(paths) : attachClipboardFiles(pastedFiles),
          ),
      );
      return true;
    },
    [attachClipboardFiles, attachPaths, streamId],
  );

  const attachable = streamId !== null;
  useEffect(() => {
    if (!attachable) return;
    let disposed = false;
    let stop: (() => void) | null = null;
    void backend
      .onFileDrag((event) => {
        if (event.type === "leave") {
          setDropTarget(false);
          return;
        }
        const zone = dropZoneRef.current();
        const within = zone !== null && fileDropOn(zone, event.x, event.y);
        if (event.type === "over") {
          setDropTarget(within);
          return;
        }
        setDropTarget(false);
        if (within) {
          void trackRef.current(attachPathsRef.current(event.paths));
        }
      })
      .then((unsubscribe) => {
        if (disposed) unsubscribe();
        else stop = unsubscribe;
      });
    return () => {
      disposed = true;
      stop?.();
      setDropTarget(false);
    };
  }, [attachable]);

  return {
    pick,
    busy: picking.isPending || uploadingCount > 0,
    paste,
    dropTarget,
    error,
  };
}
