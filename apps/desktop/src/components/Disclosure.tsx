import {
  Disclosure as HeadlessDisclosure,
  DisclosureButton,
  DisclosurePanel,
} from "@headlessui/react";
import { useState, type ReactNode } from "react";

import { readStored, writeStored } from "../lib/storage";
import { ChevronIcon } from "./Icons";

type DisclosureSize = "compact" | "large";

interface DisclosureProps {
  title: ReactNode;
  children: ReactNode | (() => ReactNode);
  defaultOpen?: boolean;
  openStorageKey?: string;
  size?: DisclosureSize;
  trailing?: ReactNode;
  variant?: "plain" | "boxed";
  className?: string;
}

const heights: Record<DisclosureSize, number> = {
  compact: 24,
  large: 32,
};

/** A collapsible section with an accessible button and optional trailing content. */
export function Disclosure({
  title,
  children,
  defaultOpen = false,
  openStorageKey,
  size = "compact",
  trailing,
  variant = "plain",
  className,
}: DisclosureProps) {
  const [initialOpen] = useState(() => {
    const stored = openStorageKey === undefined ? null : readStored(openStorageKey);
    return stored === null ? defaultOpen : stored === "true";
  });
  return (
    <HeadlessDisclosure
      defaultOpen={initialOpen}
      as="div"
      className={[
        variant === "boxed" &&
          "rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface-muted)] p-2",
        className,
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {({ open }) => (
        <>
          <div className="flex items-center gap-2">
            <DisclosureButton
              type="button"
              onClick={() => {
                if (openStorageKey !== undefined) writeStored(openStorageKey, String(!open));
              }}
              onKeyDown={(event) => {
                if (openStorageKey !== undefined && (event.key === "Enter" || event.key === " ")) {
                  writeStored(openStorageKey, String(!open));
                }
              }}
              className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 rounded-[var(--radius)] border-0 bg-transparent px-0 text-left text-[12px] text-[var(--text-muted)] hover:text-[var(--text)]"
              style={{ height: heights[size] }}
            >
              <ChevronIcon className={`shrink-0 transition-transform ${open ? "rotate-90" : ""}`} />
              <span className="min-w-0">{title}</span>
            </DisclosureButton>
            {trailing}
          </div>
          <DisclosurePanel
            className={[
              "pt-2",
              variant === "boxed" &&
                "[&_pre]:m-0 [&_pre]:max-h-[260px] [&_pre]:overflow-auto [&_pre]:whitespace-pre-wrap [&_pre]:rounded-[var(--radius)] [&_pre]:bg-[var(--surface-muted)] [&_pre]:px-3 [&_pre]:py-2.5 [&_pre]:font-[var(--font-mono)] [&_pre]:text-[11.5px] [&_pre]:select-text",
            ]
              .filter(Boolean)
              .join(" ")}
          >
            {open ? (typeof children === "function" ? children() : children) : null}
          </DisclosurePanel>
        </>
      )}
    </HeadlessDisclosure>
  );
}
