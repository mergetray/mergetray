// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mountDingus } from "../lib/dingus/host";
import { Dingus } from "./Dingus";

const handle = vi.hoisted(() => ({
  whirl: vi.fn(),
  bounce: vi.fn(),
  setMood: vi.fn(),
  dispose: vi.fn(),
}));

vi.mock("../lib/dingus/host", () => ({ mountDingus: vi.fn(() => Promise.resolve(handle)) }));

describe("Dingus", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    for (const fn of Object.values(handle)) fn.mockClear();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => {
      root.unmount();
    });
    host.remove();
    vi.unstubAllGlobals();
  });

  async function render(clicks: number, spins = 0) {
    await act(async () => {
      root.render(<Dingus size={40} mood="idle" clicks={clicks} spins={spins} />);
      // Let his scene load.
      for (let i = 0; i < 5; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }

  function him() {
    const span = host.querySelector<HTMLSpanElement>(".dingus");
    if (!span) throw new Error("Dingus isn't on the page");
    vi.spyOn(span, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 40,
      bottom: 40,
      width: 40,
      height: 40,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
    return span;
  }

  function point(span: HTMLElement, type: "pointerover" | "pointerout", x: number, y: number) {
    act(() => {
      span.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          clientX: x,
          clientY: y,
          relatedTarget: document.body,
        }),
      );
    });
  }

  it("spins when pointed at, and again only once the pointer has really left", async () => {
    await render(0);
    const span = him();
    point(span, "pointerover", 20, 20);
    expect(handle.whirl).toHaveBeenCalledTimes(1);
    point(span, "pointerout", 60, 20);
    point(span, "pointerover", 20, 20);
    expect(handle.whirl).toHaveBeenCalledTimes(2);
  });

  it("spins without being pointed at each time `spins` goes up", async () => {
    await render(0);
    expect(handle.whirl).not.toHaveBeenCalled();
    await render(0, 1);
    await render(0, 1);
    expect(handle.whirl).toHaveBeenCalledTimes(1);
    expect(handle.whirl).toHaveBeenCalledWith(1);
    expect(handle.bounce).not.toHaveBeenCalled();
  });

  it("just bounces when clicked after his spin, though pressing reads as leaving and coming back", async () => {
    await render(0);
    const span = him();
    point(span, "pointerover", 20, 20);
    // The button captures the pointer on press and lets it go on release.
    point(span, "pointerout", 20, 20);
    point(span, "pointerover", 20, 20);
    await render(1);
    expect(handle.whirl).toHaveBeenCalledTimes(1);
    expect(handle.bounce).toHaveBeenCalledTimes(1);
  });

  describe("in a custom skin", () => {
    const skin = {
      source: "export default function skin() {}",
      picture: "data:image/png;base64,AAAA",
    };
    const mount = vi.mocked(mountDingus);

    afterEach(() => {
      mount.mockReset();
      mount.mockImplementation(() => Promise.resolve(handle));
    });

    async function show(props: Partial<Parameters<typeof Dingus>[0]> = {}) {
      await act(async () => {
        root.render(<Dingus size={40} mood="idle" skin={skin} {...props} />);
        for (let i = 0; i < 5; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
      });
    }

    const picture = () => host.querySelector<HTMLImageElement>("img.dingus-picture");

    it("shows the skin's picture until the skin is drawing", async () => {
      mount.mockImplementation(() => new Promise(() => undefined));
      await show();
      expect(mount).toHaveBeenCalledWith(expect.anything(), 40, expect.any(Function), skin.source);
      expect(picture()?.getAttribute("src")).toBe(skin.picture);
    });

    it("falls back to the wizard when the skin won't load, and says why", async () => {
      const onSkinFailed = vi.fn();
      mount.mockRejectedValueOnce(new Error("Calling: glow is not defined"));
      await show({ onSkinFailed });
      expect(mount).toHaveBeenCalledTimes(2);
      expect(mount.mock.calls[1]?.[3]).toBeNull();
      expect(onSkinFailed).toHaveBeenCalledWith("Calling: glow is not defined");
    });

    it("falls back to the wizard when a drawing skin fails later", async () => {
      const onSkinFailed = vi.fn();
      await show({ onSkinFailed });
      const onLost = mount.mock.calls[0]?.[2];
      await act(async () => {
        onLost?.("slow: Its frames took too long.");
        for (let i = 0; i < 5; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
      });
      expect(handle.dispose).toHaveBeenCalled();
      expect(mount).toHaveBeenCalledTimes(2);
      expect(mount.mock.calls[1]?.[3]).toBeNull();
      expect(onSkinFailed).toHaveBeenCalledWith("slow: Its frames took too long.");
    });

    it("keeps the skin's picture instead when falling back is off", async () => {
      const onSkinFailed = vi.fn();
      mount.mockRejectedValueOnce(new Error("Loading: no"));
      await show({ onSkinFailed, fallback: false });
      expect(mount).toHaveBeenCalledTimes(1);
      expect(onSkinFailed).toHaveBeenCalledWith("Loading: no");
      expect(picture()).not.toBeNull();
    });
  });
});
