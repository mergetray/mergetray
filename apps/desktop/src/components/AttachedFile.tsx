import { Dialog, DialogPanel } from "@headlessui/react";
import { useState } from "react";

import { useAttachedImage } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import { IconButton } from "./IconButton";
import { CloseIcon, FileIcon } from "./Icons";

const IMAGE = /\.(png|jpe?g|gif|webp)$/i;

/** A file attached to an unsent message: a thumbnail for an image, or its name. */
export function AttachedFile({
  streamId,
  path,
  onRemove,
}: {
  streamId: StreamId;
  path: string;
  onRemove: () => void;
}) {
  const isImage = IMAGE.test(path);
  const image = useAttachedImage(streamId, path, isImage);
  // The data that couldn't be shown, so a repaired file gets another try.
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const name = path.split("/").at(-1) ?? path;
  const src = image.data;

  // An image that can't be shown can still be attached, so it keeps its name.
  if (!isImage || image.isError || src === failedSrc) {
    return (
      <span className="session-file" title={path}>
        <FileIcon className="session-file-icon" />
        {name}
        <button type="button" aria-label={`Remove ${path}`} onClick={onRemove}>
          ×
        </button>
      </span>
    );
  }

  return (
    <span className="session-image">
      <button
        type="button"
        className="session-image-open"
        aria-label={`Preview ${name}`}
        title={path}
        disabled={src === undefined}
        onClick={() => {
          setPreviewing(true);
        }}
      >
        {src !== undefined && (
          <img
            src={src}
            alt=""
            onError={() => {
              setFailedSrc(src);
            }}
          />
        )}
      </button>
      <IconButton
        variant="outline"
        className="session-image-remove"
        label={`Remove ${path}`}
        title="Remove"
        onClick={onRemove}
      >
        <CloseIcon />
      </IconButton>
      {previewing && src !== undefined && (
        <ImagePreview
          src={src}
          name={name}
          onClose={() => {
            setPreviewing(false);
          }}
        />
      )}
    </span>
  );
}

/** The whole image over the window. Escape or a click outside it closes it. */
function ImagePreview({ src, name, onClose }: { src: string; name: string; onClose: () => void }) {
  return (
    <Dialog open onClose={onClose} aria-label={name} className="relative z-50">
      {/* The Design tab's page is a native view above the interface: it fades out under this. */}
      <div
        className="fixed inset-0 bg-black/60 backdrop-blur-[2px]"
        aria-hidden="true"
        data-preview-fade=""
      />
      <div className="fixed inset-0 flex items-center justify-center p-10">
        <DialogPanel className="relative">
          <img
            src={src}
            alt={name}
            className="block max-h-[calc(100vh-80px)] max-w-[calc(100vw-80px)] rounded-[var(--radius)] object-contain shadow-[var(--shadow)]"
          />
          <IconButton
            variant="outline"
            size="standard"
            label="Close preview"
            className="absolute top-2 right-2"
            onClick={onClose}
          >
            <CloseIcon />
          </IconButton>
        </DialogPanel>
      </div>
    </Dialog>
  );
}
