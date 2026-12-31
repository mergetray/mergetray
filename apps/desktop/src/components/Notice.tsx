import { Disclosure, DisclosureButton, DisclosurePanel } from "@headlessui/react";
import type { ReactNode } from "react";

import { Button, type ButtonProps } from "./Button";
import { CheckIcon, ClockIcon, CloseIcon, WarningIcon } from "./Icons";
import { IconButton } from "./IconButton";

type NoticeTone = "neutral" | "success" | "warning" | "danger";
type NoticeSize = "compact" | "standard";

interface NoticeProps {
  tone?: NoticeTone;
  children?: ReactNode;
  action?: (Omit<ButtonProps, "children"> & { label: string }) | undefined;
  detail?: string | undefined;
  onDismiss?: () => void;
  size?: NoticeSize;
  className?: string;
}

const tones: Record<NoticeTone, string> = {
  neutral: "border-[var(--border)] bg-[var(--surface-muted)]",
  success: "border-[var(--done)] bg-[var(--done-bg)]",
  warning: "border-[var(--border)] bg-[var(--warning-bg)]",
  danger: "border-transparent bg-[var(--danger-bg)]",
};

const iconColors: Record<NoticeTone, string> = {
  neutral: "text-[var(--text-muted)]",
  success: "text-[var(--done)]",
  warning: "text-[var(--danger)]",
  danger: "text-[var(--danger)]",
};

const icons: Record<NoticeTone, ReactNode> = {
  neutral: <ClockIcon />,
  success: <CheckIcon />,
  warning: <WarningIcon />,
  danger: <WarningIcon />,
};

const sizes: Record<NoticeSize, string> = {
  compact: "gap-2 px-2.5 py-1.5 text-[12px]",
  standard: "gap-2.5 px-3 py-2.5 text-[13px]",
};

/** A themed callout with an optional action, raw detail, and dismiss control. */
export function Notice({
  tone = "warning",
  children,
  action,
  detail,
  onDismiss,
  size = "standard",
  className,
}: NoticeProps) {
  return (
    <div
      role={tone === "danger" ? "alert" : "status"}
      className={`flex min-w-0 items-start rounded-[var(--radius)] border border-solid ${tones[tone]} ${sizes[size]} ${className ?? ""}`}
    >
      <span className={`mt-0.5 shrink-0 [&_svg]:size-4 ${iconColors[tone]}`} aria-hidden="true">
        {icons[tone]}
      </span>
      <div className="flex min-w-0 flex-1 flex-col items-start gap-1">
        {children}
        {detail && (
          <Disclosure>
            {({ open }) => (
              <>
                <DisclosureButton className="cursor-pointer border-0 bg-transparent p-0 text-[var(--link)]">
                  {open ? "Hide details" : "Show details"}
                </DisclosureButton>
                <DisclosurePanel className="mt-1 max-h-40 max-w-full cursor-text overflow-auto whitespace-pre-wrap font-[family-name:var(--font-mono)] text-[11.5px] select-text">
                  {detail}
                </DisclosurePanel>
              </>
            )}
          </Disclosure>
        )}
      </div>
      {action && <Button {...action}>{action.label}</Button>}
      {onDismiss && (
        <IconButton label="Dismiss notice" size="compact" onClick={onDismiss}>
          <CloseIcon />
        </IconButton>
      )}
    </div>
  );
}
