// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { DeviceId } from "../bindings/DeviceId";
import { NewStreamButton } from "./NewStreamButton";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

const menuItems = () =>
  [...document.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent);

function render(props: Parameters<typeof NewStreamButton>[0]) {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(<NewStreamButton {...props} />);
  });
  return {
    host,
    mainButton: () => host.querySelector<HTMLButtonElement>("button.new-stream-button"),
    menuTrigger: () =>
      host.querySelector<HTMLButtonElement>(
        'button[aria-haspopup="menu"][title="New stream on another computer"]',
      ),
    close: () => {
      act(() => {
        root.unmount();
      });
    },
  };
}

it("renders a single button with no machine menu when no remote computers are connected", () => {
  const onClick = vi.fn<(deviceId?: DeviceId) => void>();
  const view = render({ creating: false, onClick });
  try {
    expect(view.menuTrigger()).toBeNull();
    act(() => {
      view.mainButton()?.click();
    });
    expect(onClick).toHaveBeenCalledExactlyOnceWith(undefined);
  } finally {
    view.close();
  }
});

it("offers connected remote computers and Quick stream in the split menu", async () => {
  const onClick = vi.fn<(deviceId?: DeviceId) => void>();
  const onQuickStream = vi.fn<() => void>();
  const view = render({
    creating: false,
    onClick,
    onQuickStream,
    remoteMachines: [
      { deviceId: "dev-studio", name: "Mac Studio" },
      { deviceId: "dev-mini", name: "Mac mini" },
    ],
  });
  try {
    act(() => {
      view.mainButton()?.click();
    });
    expect(onClick).toHaveBeenLastCalledWith(undefined);

    await act(async () => {
      view.menuTrigger()?.click();
      await Promise.resolve();
    });
    const labels = menuItems();
    expect(labels).toContain("This Mac");
    expect(labels).toContain("Mac Studio");
    expect(labels).toContain("Mac mini");
    expect(labels.some((label) => label.includes("Quick stream"))).toBe(true);

    const studioItem = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(
      (item) => item.textContent === "Mac Studio",
    );
    await act(async () => {
      studioItem?.click();
      await Promise.resolve();
    });
    expect(onClick).toHaveBeenLastCalledWith("dev-studio");

    await act(async () => {
      view.menuTrigger()?.click();
      await Promise.resolve();
    });
    const quickItem = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(
      (item) => item.textContent.includes("Quick stream"),
    );
    await act(async () => {
      quickItem?.click();
      await Promise.resolve();
    });
    expect(onQuickStream).toHaveBeenCalledTimes(1);
  } finally {
    view.close();
  }
});

it("disables both the main button and the machine menu while creating", () => {
  const onClick = vi.fn<(deviceId?: DeviceId) => void>();
  const view = render({
    creating: true,
    onClick,
    remoteMachines: [{ deviceId: "dev-studio", name: "Mac Studio" }],
  });
  try {
    expect(view.mainButton()?.disabled).toBe(true);
    expect(view.menuTrigger()?.disabled).toBe(true);
  } finally {
    view.close();
  }
});
