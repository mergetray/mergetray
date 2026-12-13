import { Tab, TabGroup, TabList } from "@headlessui/react";
import type { ReactNode } from "react";

/** page: the tabs under a page title (Overview, Automate, Settings), with room above their line. */
type TabsSize = "standard" | "large" | "page";
type TabsVariant = "underline" | "tabs";
export type TabsStatusTone = "active" | "attention" | "done" | "muted" | "danger";

export interface TabsItem<T extends string> {
  value: T;
  label: string;
  icon?: ReactNode;
  badge?: ReactNode;
  status?: { tone: TabsStatusTone; label: string } | undefined;
  disabled?: boolean;
  faded?: boolean;
  fixed?: boolean;
  onClose?: () => void;
}

interface TabsProps<T extends string> {
  value: T;
  onChange: (value: T) => void;
  items: readonly TabsItem<T>[];
  variant?: TabsVariant;
  size?: TabsSize;
  label: string;
  trailing?: ReactNode;
  className?: string;
}

const heights: Record<TabsSize, string> = {
  standard: "h-7 text-xs",
  large: "h-8 text-[13px]",
  page: "h-10 text-[14px]",
};

const statusColors: Record<TabsStatusTone, string> = {
  active: "bg-[var(--active)]",
  attention: "bg-[var(--needs-you)]",
  done: "bg-[var(--done)]",
  muted: "bg-[var(--snoozed)]",
  danger: "bg-[var(--danger)]",
};

/** Keyboard-accessible tabs: "underline" for text tabs, "tabs" for square tabs that join the content below. */
export function Tabs<T extends string>({
  value,
  onChange,
  items,
  variant = "underline",
  size = "standard",
  label,
  trailing,
  className,
}: TabsProps<T>) {
  const selectedIndex = items.findIndex((item) => item.value === value);
  return (
    <TabGroup
      selectedIndex={selectedIndex}
      onChange={(index) => {
        const item = items[index];
        if (item) onChange(item.value);
      }}
    >
      <div
        className={[
          "flex min-w-0 items-center border-b border-[var(--border)]",
          className ?? "",
        ].join(" ")}
      >
        <TabList
          aria-label={label}
          className={variant === "underline" ? "flex min-w-0 gap-5" : "flex min-w-0 items-end pt-1"}
        >
          {items.map((item) => (
            <div
              key={item.value}
              className={[
                item.fixed ? "flex shrink-0 items-center" : "flex min-w-0 items-center",
                variant === "tabs" ? "-ml-px first:ml-0" : "",
                variant === "tabs" && item.onClose ? "tab-with-close" : "",
              ].join(" ")}
            >
              <Tab
                disabled={item.disabled ?? false}
                title={item.label}
                className={[
                  "inline-flex min-w-0 items-center gap-1.5 whitespace-nowrap text-[var(--text-muted)] hover:text-[var(--text)] data-selected:font-medium data-selected:text-[var(--text)]",
                  heights[size],
                  variant === "underline"
                    ? [
                        "relative isolate -mb-px border-0 border-b-2 border-solid border-transparent bg-transparent px-0 data-selected:border-[var(--accent)] focus-visible:outline-none before:pointer-events-none before:absolute before:-z-10 before:inset-x-[-8px] before:rounded-[6px] before:content-[''] focus-visible:before:bg-[var(--surface-hover)] focus-visible:before:shadow-[inset_0_0_0_1px_var(--border-strong)]",
                        size === "page"
                          ? "before:top-1.5 before:bottom-2"
                          : "before:top-0.5 before:bottom-1.5",
                      ].join(" ")
                    : item.onClose
                      ? "max-w-[260px] border-0 bg-transparent pl-3 pr-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--focus)]"
                      : "-mb-px max-w-[260px] rounded-none border border-solid border-[var(--border)] bg-[var(--surface-muted)] px-3 hover:bg-[var(--surface-hover)] data-selected:border-b-[var(--surface)] data-selected:bg-[var(--surface)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--focus)]",
                  item.faded ? "opacity-60 data-selected:opacity-100" : "",
                  variant === "tabs" && item.fixed ? "tab-creation" : "",
                ].join(" ")}
              >
                {item.status && (
                  <span
                    title={item.status.label}
                    className={`size-[7px] shrink-0 rounded-full ${statusColors[item.status.tone]}`}
                  />
                )}
                {item.icon}
                <span className="min-w-0 truncate">{item.label}</span>
                {item.badge}
              </Tab>
              {item.onClose && (
                <button
                  type="button"
                  aria-label={`Close ${item.label}`}
                  onClick={item.onClose}
                  className="mr-1 flex size-5 shrink-0 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)]"
                >
                  ×
                </button>
              )}
            </div>
          ))}
        </TabList>
        {trailing && <div className="ml-auto shrink-0">{trailing}</div>}
      </div>
    </TabGroup>
  );
}
