import { Dialog, DialogPanel, DialogTitle, Description } from "@headlessui/react";
import type { ReactNode, RefObject } from "react";

import { IconButton } from "./IconButton";
import { CloseIcon } from "./Icons";

/** large: most of the window, for long text like a pull request description; its body fills the height. */
type ModalSize = "standard" | "wide" | "large";

interface ModalProps {
  open: boolean;
  onClose: () => void;
  title: string;
  description?: string;
  size?: ModalSize;
  footer?: ReactNode;
  initialFocus?: RefObject<HTMLElement | null>;
  busy?: boolean;
  children: ReactNode;
}

const widths: Record<ModalSize, string> = {
  standard: "w-[min(520px,calc(100vw-48px))]",
  wide: "w-[min(640px,calc(100vw-48px))]",
  large: "h-[min(880px,calc(100vh-80px))] w-[min(960px,calc(100vw-48px))]",
};

/** A focused, scroll-locked dialog with a shared header, body, and footer. */
export function Modal({
  open,
  onClose,
  title,
  description,
  size = "standard",
  footer,
  initialFocus,
  busy = false,
  children,
}: ModalProps) {
  const close = () => {
    if (!busy) onClose();
  };

  return (
    <Dialog
      open={open}
      onClose={close}
      {...(initialFocus ? { initialFocus } : {})}
      className="relative z-50"
    >
      {/* The Design tab's page is a native view above the interface: it fades out under this. */}
      <div
        className="fixed inset-0 bg-black/25 backdrop-blur-[2px]"
        aria-hidden="true"
        data-preview-fade=""
      />
      <div className="fixed inset-0 flex items-center justify-center overflow-y-auto p-6">
        <DialogPanel
          className={`flex max-h-[calc(100vh-80px)] flex-col overflow-hidden rounded-[var(--radius-large)] border border-solid border-[var(--border)] bg-[var(--surface)] text-[var(--text)] shadow-[var(--shadow)] ${widths[size]}`}
        >
          <header className="flex items-center justify-between px-5 pt-4 pb-3">
            <div>
              <DialogTitle className="text-[15px] font-semibold">{title}</DialogTitle>
              {description !== undefined && (
                <Description className="text-[13px] text-[var(--text-muted)]">
                  {description}
                </Description>
              )}
            </div>
            <IconButton label="Close" size="standard" disabled={busy} onClick={close}>
              <CloseIcon />
            </IconButton>
          </header>
          <div
            className={`flex min-h-0 flex-col gap-3.5 overflow-y-auto px-5 pt-1 pb-[18px] ${size === "large" ? "flex-1" : ""}`}
          >
            {children}
          </div>
          {footer !== undefined && (
            <footer
              data-modal-footer
              className="flex justify-end gap-2 border-t border-solid border-[var(--border)] px-5 py-3"
            >
              {footer}
            </footer>
          )}
        </DialogPanel>
      </div>
    </Dialog>
  );
}
