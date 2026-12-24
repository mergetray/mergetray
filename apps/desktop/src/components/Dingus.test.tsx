// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Dingus } from "./Dingus";

const handle = vi.hoisted(() => ({
  whirl: vi.fn(),
  bounce: vi.fn(),
  setMood: vi.fn(),
  dispose: vi.fn(),
}));

vi.mock("../lib/dingus/scene", () => ({ mountDingus: vi.fn(() => Promise.resolve(handle)) }));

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
});
