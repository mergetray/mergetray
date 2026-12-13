// @vitest-environment happy-dom
import type { Vector2 } from "three";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const rendererState: {
  renderCount: number;
  lastCameraPos: [number, number, number];
  disposed: number;
} = vi.hoisted(() => ({
  renderCount: 0,
  lastCameraPos: [0, 0, 0],
  disposed: 0,
}));

vi.mock("three", async () => {
  const actual = await vi.importActual<typeof import("three")>("three");
  class FakeWebGLRenderer {
    readonly domElement: HTMLCanvasElement;
    private width = 300;
    private height = 150;

    constructor() {
      this.domElement = document.createElement("canvas");
    }

    setPixelRatio() {
      // No-op in headless test.
    }

    setClearColor() {
      // No-op in headless test.
    }

    getSize(target: Vector2) {
      return target.set(this.width, this.height);
    }

    setSize(width: number, height: number) {
      this.width = width;
      this.height = height;
      this.domElement.width = width;
      this.domElement.height = height;
    }

    render(_scene: unknown, camera: { position: { x: number; y: number; z: number } }) {
      rendererState.renderCount += 1;
      rendererState.lastCameraPos = [camera.position.x, camera.position.y, camera.position.z];
    }

    dispose() {
      rendererState.disposed += 1;
    }

    forceContextLoss() {
      // No-op in headless test.
    }
  }
  return { ...actual, WebGLRenderer: FakeWebGLRenderer };
});

import { mountExplodedModule } from "./scene";

interface TestHarness {
  host: HTMLDivElement;
  now: () => number;
  pendingFrames: () => number;
  stepFrame: (dtMs?: number) => boolean;
  drainFrames: (maxFrames?: number, dtMs?: number) => number;
  triggerResize: (width: number, height: number) => void;
  triggerIntersect: (isIntersecting: boolean) => void;
  setReducedMotion: (reduce: boolean) => void;
  cleanup: () => void;
}

function createHarness(): TestHarness {
  let currentNow = 1000;
  let nextRafId = 1;
  const rafQueue = new Map<number, FrameRequestCallback>();
  let reducedMotion = false;
  let hostWidth = 640;
  let hostHeight = 480;
  const resizeCallbacks: (() => void)[] = [];
  const intersectionCallbacks: ((entries: { isIntersecting: boolean }[]) => void)[] = [];

  vi.spyOn(window.performance, "now").mockImplementation(() => currentNow);
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
    const id = nextRafId++;
    rafQueue.set(id, cb);
    return id;
  });
  vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
    rafQueue.delete(id);
  });
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query.includes("prefers-reduced-motion") ? reducedMotion : false,
    media: query,
  }));

  class FakeIntersectionObserver {
    constructor(cb: (entries: { isIntersecting: boolean }[]) => void) {
      intersectionCallbacks.push(cb);
    }
    observe() {
      // Controlled by test via triggerIntersect.
    }
    disconnect() {
      // No-op.
    }
  }
  class FakeResizeObserver {
    constructor(cb: () => void) {
      resizeCallbacks.push(cb);
    }
    observe() {
      // Controlled by test via triggerResize.
    }
    disconnect() {
      // No-op.
    }
  }
  vi.stubGlobal("IntersectionObserver", FakeIntersectionObserver);
  vi.stubGlobal("ResizeObserver", FakeResizeObserver);

  const host = document.createElement("div");
  Object.defineProperty(host, "clientWidth", { configurable: true, get: () => hostWidth });
  Object.defineProperty(host, "clientHeight", { configurable: true, get: () => hostHeight });
  document.body.append(host);

  const stepFrame = (dtMs = 16) => {
    const first = rafQueue.entries().next();
    if (first.done) return false;
    const [id, cb] = first.value;
    rafQueue.delete(id);
    currentNow += dtMs;
    cb(currentNow);
    return true;
  };

  const drainFrames = (maxFrames = 240, dtMs = 16) => {
    let ran = 0;
    while (ran < maxFrames && stepFrame(dtMs)) ran += 1;
    return ran;
  };

  return {
    host,
    now: () => currentNow,
    pendingFrames: () => rafQueue.size,
    stepFrame,
    drainFrames,
    triggerResize(width, height) {
      hostWidth = width;
      hostHeight = height;
      for (const cb of resizeCallbacks) cb();
    },
    triggerIntersect(isIntersecting) {
      for (const cb of intersectionCallbacks) cb([{ isIntersecting }]);
    },
    setReducedMotion(reduce) {
      reducedMotion = reduce;
    },
    cleanup() {
      host.remove();
      rafQueue.clear();
    },
  };
}

function stubCanvasRect(host: HTMLElement, width = 640, height = 480) {
  const canvas = host.querySelector("canvas");
  if (!canvas) throw new Error("Expected canvas");
  Object.defineProperty(canvas, "clientWidth", { configurable: true, get: () => width });
  Object.defineProperty(canvas, "clientHeight", { configurable: true, get: () => height });
  canvas.setPointerCapture = vi.fn();
  canvas.releasePointerCapture = vi.fn();
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({
    x: 0,
    y: 0,
    left: 0,
    top: 0,
    right: width,
    bottom: height,
    width,
    height,
    toJSON: () => ({}),
  });
  return canvas;
}

describe("mountExplodedModule render loop", () => {
  let harness: TestHarness;

  beforeEach(() => {
    rendererState.renderCount = 0;
    rendererState.lastCameraPos = [0, 0, 0];
    rendererState.disposed = 0;
    harness = createHarness();
  });

  afterEach(() => {
    harness.cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("stops the render loop after the initial frame on focused desktop tabs", () => {
    const handle = mountExplodedModule(harness.host, "code", {
      label: "No changes yet",
      fill: true,
      apart: false,
    });
    const canvas = stubCanvasRect(harness.host);
    try {
      expect(harness.pendingFrames()).toBe(1);
      expect(harness.stepFrame()).toBe(true);
      expect(rendererState.renderCount).toBe(1);
      expect(harness.pendingFrames()).toBe(0);

      // Re-focusing the window does not restart an idle loop.
      window.dispatchEvent(new Event("focus"));
      expect(harness.pendingFrames()).toBe(0);

      // Moving the pointer over an assembled desktop module does not schedule frames.
      canvas.dispatchEvent(
        new PointerEvent("pointermove", { clientX: 320, clientY: 240, pointerType: "mouse" }),
      );
      expect(harness.pendingFrames()).toBe(0);
    } finally {
      handle.dispose();
    }
  });

  it("animates explode and assemble transitions to completion, then stops", () => {
    const handle = mountExplodedModule(harness.host, "pullRequest", {
      label: "No pull request yet",
      fill: true,
      apart: false,
    });
    try {
      harness.drainFrames(10);
      expect(harness.pendingFrames()).toBe(0);
      const beforeToggle = rendererState.renderCount;

      handle.toggle();
      expect(harness.pendingFrames()).toBe(1);
      const explodeFrames = harness.drainFrames(150);
      expect(explodeFrames).toBeGreaterThan(10);
      expect(harness.pendingFrames()).toBe(0);
      expect(harness.host.style.getPropertyValue("--exploded-progress")).toBe("1.0000");
      expect(rendererState.renderCount).toBe(beforeToggle + explodeFrames);

      handle.toggle();
      const assembleFrames = harness.drainFrames(150);
      expect(assembleFrames).toBeGreaterThan(10);
      expect(harness.pendingFrames()).toBe(0);
      expect(harness.host.style.getPropertyValue("--exploded-progress")).toBe("0.0000");
    } finally {
      handle.dispose();
    }
  });

  it("wakes on orbit drag, settles through damping, and stops", () => {
    const handle = mountExplodedModule(harness.host, "build", { fill: true, apart: false });
    const canvas = stubCanvasRect(harness.host);
    try {
      harness.drainFrames(10);
      expect(harness.pendingFrames()).toBe(0);
      const startCam = [...rendererState.lastCameraPos];

      canvas.dispatchEvent(
        new PointerEvent("pointerdown", {
          pointerId: 1,
          button: 0,
          buttons: 1,
          clientX: 320,
          clientY: 240,
          isPrimary: true,
          pointerType: "mouse",
        }),
      );
      canvas.ownerDocument.dispatchEvent(
        new PointerEvent("pointermove", {
          pointerId: 1,
          button: 0,
          buttons: 1,
          clientX: 400,
          clientY: 220,
          isPrimary: true,
          pointerType: "mouse",
        }),
      );
      canvas.ownerDocument.dispatchEvent(
        new PointerEvent("pointerup", {
          pointerId: 1,
          button: 0,
          buttons: 0,
          clientX: 400,
          clientY: 220,
          isPrimary: true,
          pointerType: "mouse",
        }),
      );

      expect(harness.pendingFrames()).toBe(1);
      const dampingFrames = harness.drainFrames(300);
      expect(dampingFrames).toBeGreaterThan(5);
      expect(dampingFrames).toBeLessThan(300);
      expect(harness.pendingFrames()).toBe(0);
      expect(rendererState.lastCameraPos).not.toEqual(startCam);
    } finally {
      handle.dispose();
    }
  });

  it("wakes on wheel zoom, theme mutation, resize, and shimmer, then stops", async () => {
    const handle = mountExplodedModule(harness.host, "code", {
      fill: true,
      zoom: true,
      apart: false,
    });
    const canvas = stubCanvasRect(harness.host);
    try {
      harness.drainFrames(10);
      expect(harness.pendingFrames()).toBe(0);
      const initialPpu = harness.host.style.getPropertyValue("--exploded-ppu");

      // Wheel zoom renders one updated frame and stops.
      canvas.dispatchEvent(new WheelEvent("wheel", { deltaY: -120, cancelable: true }));
      expect(harness.pendingFrames()).toBe(1);
      expect(harness.drainFrames(10)).toBe(1);
      expect(harness.pendingFrames()).toBe(0);
      expect(harness.host.style.getPropertyValue("--exploded-ppu")).not.toBe(initialPpu);

      // Resize renders one updated frame and stops.
      harness.triggerResize(800, 600);
      expect(harness.pendingFrames()).toBe(1);
      expect(harness.drainFrames(10)).toBe(1);
      expect(harness.pendingFrames()).toBe(0);

      // Theme change renders one updated frame and stops.
      document.documentElement.setAttribute("data-theme", "dark");
      await Promise.resolve();
      expect(harness.pendingFrames()).toBe(1);
      expect(harness.drainFrames(10)).toBe(1);
      expect(harness.pendingFrames()).toBe(0);

      // Shimmer runs for its full duration and stops.
      handle.shimmer();
      expect(harness.pendingFrames()).toBe(1);
      const shimmerFrames = harness.drainFrames(200);
      expect(shimmerFrames).toBeGreaterThan(50);
      expect(shimmerFrames).toBeLessThan(200);
      expect(harness.pendingFrames()).toBe(0);
    } finally {
      document.documentElement.removeAttribute("data-theme");
      handle.dispose();
    }
  });

  it("stops WebGL rendering once a hovered part settles while apart, and clears on leave", () => {
    const handle = mountExplodedModule(harness.host, "code", { fill: true, apart: true });
    const canvas = stubCanvasRect(harness.host);
    try {
      harness.drainFrames(10);
      expect(harness.pendingFrames()).toBe(0);

      // Move the pointer along the module's vertical center until it hits an exploded part.
      let hoverFrames = 0;
      for (let y = 180; y <= 340; y += 10) {
        canvas.dispatchEvent(
          new PointerEvent("pointermove", { clientX: 320, clientY: y, pointerType: "mouse" }),
        );
        expect(harness.pendingFrames()).toBe(1);
        hoverFrames = harness.drainFrames(200);
        if (document.querySelector(".exploded-tip.on") !== null) break;
      }
      expect(document.querySelector(".exploded-tip.on")).not.toBeNull();
      expect(hoverFrames).toBeGreaterThan(5);
      expect(hoverFrames).toBeLessThan(200);
      expect(harness.pendingFrames()).toBe(0);

      // Leaving the canvas lowers the hovered part and stops.
      canvas.dispatchEvent(new PointerEvent("pointerleave", { pointerType: "mouse" }));
      expect(harness.pendingFrames()).toBe(1);
      const leaveFrames = harness.drainFrames(200);
      expect(leaveFrames).toBeGreaterThan(5);
      expect(leaveFrames).toBeLessThan(200);
      expect(harness.pendingFrames()).toBe(0);
      expect(document.querySelector(".exploded-tip.on")).toBeNull();
    } finally {
      handle.dispose();
    }
  });

  it("keeps continuous motion when idleMotion is enabled, unless blurred or reduced motion", () => {
    const homepage = mountExplodedModule(harness.host, "code", {
      fill: true,
      apart: false,
      idleMotion: true,
      pauseOnBlur: false,
    });
    try {
      for (let i = 0; i < 10; i++) {
        expect(harness.stepFrame()).toBe(true);
        expect(harness.pendingFrames()).toBe(1);
      }
    } finally {
      homepage.dispose();
    }

    const pausable = mountExplodedModule(harness.host, "code", {
      fill: true,
      apart: false,
      idleMotion: true,
      pauseOnBlur: true,
    });
    try {
      expect(harness.stepFrame()).toBe(true);
      expect(harness.pendingFrames()).toBe(1);
      window.dispatchEvent(new Event("blur"));
      expect(harness.pendingFrames()).toBe(0);
      window.dispatchEvent(new Event("focus"));
      expect(harness.pendingFrames()).toBe(1);
    } finally {
      pausable.dispose();
    }

    const pausableApart = mountExplodedModule(harness.host, "code", {
      fill: true,
      apart: true,
      idleMotion: true,
      pauseOnBlur: true,
    });
    try {
      expect(harness.stepFrame()).toBe(true);
      expect(harness.pendingFrames()).toBe(1);
      window.dispatchEvent(new Event("blur"));
      harness.drainFrames(10);
      expect(harness.pendingFrames()).toBe(0);

      // Rendering a frame while blurred (e.g. from a resize) must not stop focus from resuming.
      harness.triggerResize(800, 600);
      expect(harness.pendingFrames()).toBe(1);
      expect(harness.stepFrame()).toBe(true);
      expect(harness.pendingFrames()).toBe(0);

      window.dispatchEvent(new Event("focus"));
      expect(harness.pendingFrames()).toBe(1);
      expect(harness.stepFrame()).toBe(true);
      expect(harness.pendingFrames()).toBe(1);
    } finally {
      pausableApart.dispose();
    }

    harness.setReducedMotion(true);
    const reduced = mountExplodedModule(harness.host, "code", {
      fill: true,
      apart: false,
      idleMotion: true,
      pauseOnBlur: false,
    });
    try {
      expect(harness.stepFrame()).toBe(true);
      expect(harness.pendingFrames()).toBe(0);
    } finally {
      reduced.dispose();
    }
  });

  it("cancels pending animation frames when scrolled out of view", () => {
    const handle = mountExplodedModule(harness.host, "code", { fill: true, apart: false });
    try {
      harness.drainFrames(10);
      handle.toggle();
      expect(harness.pendingFrames()).toBe(1);

      harness.triggerIntersect(false);
      expect(harness.pendingFrames()).toBe(0);

      harness.triggerIntersect(true);
      expect(harness.pendingFrames()).toBe(1);
      harness.drainFrames(150);
      expect(harness.pendingFrames()).toBe(0);
      expect(harness.host.style.getPropertyValue("--exploded-progress")).toBe("1.0000");
    } finally {
      handle.dispose();
    }
  });
});
