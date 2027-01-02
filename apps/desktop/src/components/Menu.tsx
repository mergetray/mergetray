import { Menu as HeadlessMenu, MenuButton, MenuItem, MenuItems } from "@headlessui/react";
import { useRef, type ReactNode, type RefObject } from "react";

import { Button, type ButtonSize, type ButtonVariant } from "./Button";
import { CheckIcon, ChevronIcon } from "./Icons";
import { useTopLayerPopover } from "./useTopLayerPopover";

export type MenuEntry =
  /** The description is a second, quieter line. */
  | { label: string; description?: string; onSelect: () => void; disabled?: boolean }
  | { type: "separator" }
  /** Names the group of items below it, such as one set of snooze times. */
  | { type: "heading"; label: string }
  /** An option for the other items, such as what a snooze covers; toggling
   *  it keeps the menu open. */
  | { type: "checkbox"; label: string; checked: boolean; onChange: (checked: boolean) => void };

interface MenuProps {
  label: ReactNode;
  icon?: ReactNode;
  title?: string;
  items: readonly MenuEntry[];
  align?: "start" | "end";
  variant?: ButtonVariant;
  size?: ButtonSize;
  buttonClassName?: string;
  disabled?: boolean;
  loading?: boolean;
}

/** A keyboard accessible action menu positioned in the top layer. */
export function Menu({
  label,
  icon,
  title,
  items,
  align = "start",
  variant = "outline",
  size = "standard",
  buttonClassName,
  disabled = false,
  loading = false,
}: MenuProps) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLElement>(null);

  return (
    <HeadlessMenu>
      {({ open }) => (
        <>
          <MenuButton
            as={Button}
            ref={buttonRef}
            variant={variant}
            size={size}
            {...(buttonClassName === undefined ? {} : { className: buttonClassName })}
            disabled={disabled || loading}
            loading={loading}
            {...(title === undefined ? {} : { title })}
            iconLeft={icon}
            iconRight={
              icon === undefined ? (
                <ChevronIcon
                  className={`size-3 rotate-90 ${variant === "solid" ? "opacity-75" : "text-[var(--text-muted)]"}`}
                />
              ) : undefined
            }
          >
            {icon === undefined ? label : <span className="sr-only">{label}</span>}
          </MenuButton>
          <MenuPanel
            buttonRef={buttonRef}
            panelRef={panelRef}
            open={open}
            align={align}
            items={items}
          />
        </>
      )}
    </HeadlessMenu>
  );
}

function MenuPanel({
  buttonRef,
  panelRef,
  open,
  align,
  items,
}: {
  buttonRef: RefObject<HTMLButtonElement | null>;
  panelRef: RefObject<HTMLElement | null>;
  open: boolean;
  align: "start" | "end";
  items: readonly MenuEntry[];
}) {
  useTopLayerPopover(buttonRef, panelRef, open, align, 220);

  return (
    <MenuItems
      ref={panelRef}
      popover="manual"
      className="flex flex-col gap-0.5 overflow-y-auto rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] p-1 shadow-[var(--shadow)] outline-none"
      style={{
        position: "fixed",
        margin: 0,
        width: "max-content",
        maxWidth: "min(360px, calc(100vw - 16px))",
        maxHeight: "min(480px, calc(100vh - 16px))",
      }}
    >
      {items.map((item, index) => {
        if ("type" in item && item.type === "checkbox") {
          return (
            <MenuItem key={index}>
              <button
                type="button"
                role="menuitemcheckbox"
                aria-checked={item.checked}
                onClick={(event) => {
                  // Keeps the menu open, so the choice can be made first.
                  event.preventDefault();
                  item.onChange(!item.checked);
                }}
                className="flex w-full cursor-default items-center gap-2 rounded-[5px] border-0 bg-transparent px-2.5 py-1.5 text-left text-[13px] text-[var(--text)] data-focus:bg-[var(--surface-hover)]"
              >
                <span
                  aria-hidden="true"
                  className={`grid size-3.5 flex-none place-items-center rounded-[3px] border border-solid ${item.checked ? "border-[var(--active)] bg-[var(--active)] text-white" : "border-[var(--border-strong)]"}`}
                >
                  {item.checked && <CheckIcon className="size-2.5" strokeWidth={2.5} />}
                </span>
                <span className="flex-1">{item.label}</span>
              </button>
            </MenuItem>
          );
        }
        if ("type" in item) {
          return item.type === "separator" ? (
            <div key={index} role="separator" className="my-1 h-px bg-[var(--border)]" />
          ) : (
            <div
              key={index}
              role="presentation"
              className="px-2.5 pt-1.5 pb-0.5 text-[11px] font-semibold text-[var(--text-muted)]"
            >
              {item.label}
            </div>
          );
        }
        return (
          <MenuItem key={index} disabled={item.disabled ?? false}>
            <button
              type="button"
              onClick={item.onSelect}
              disabled={item.disabled ?? false}
              className="flex w-full cursor-default items-center gap-2 rounded-[5px] border-0 bg-transparent px-2.5 py-1.5 text-left text-[13px] text-[var(--text)] data-focus:bg-[var(--surface-hover)] disabled:opacity-50"
            >
              <span className="flex-1">
                {item.label}
                {item.description !== undefined && (
                  <span className="block text-[12px] text-[var(--text-muted)]">
                    {item.description}
                  </span>
                )}
              </span>
            </button>
          </MenuItem>
        );
      })}
    </MenuItems>
  );
}
