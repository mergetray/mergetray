// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { readHostMessage, readSkinMessage } from "./protocol";

class FakeOffscreenCanvas {
  readonly fake = true;
}

describe("readHostMessage", () => {
  beforeEach(() => {
    vi.stubGlobal("OffscreenCanvas", FakeOffscreenCanvas);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  const mount = {
    type: "mount",
    canvas: new FakeOffscreenCanvas(),
    size: 40,
    pixelRatio: 2,
    mood: "idle",
    reducedMotion: false,
    focused: true,
    accent: "#fbbf24",
    source: null,
  };

  it("reads a mount with a canvas", () => {
    expect(readHostMessage(mount)).toEqual(mount);
  });

  it("reads a mount with a skin's module", () => {
    const skin = { ...mount, source: "export default function skin() {}" };
    expect(readHostMessage(skin)).toEqual(skin);
    expect(readHostMessage({ ...mount, source: 42 })).toBeNull();
    expect(readHostMessage({ ...mount, source: undefined })).toBeNull();
  });

  it("refuses a mount without a real canvas or with bad numbers", () => {
    expect(readHostMessage({ ...mount, canvas: {} })).toBeNull();
    expect(readHostMessage({ ...mount, size: Number.NaN })).toBeNull();
    expect(readHostMessage({ ...mount, size: -1 })).toBeNull();
    expect(readHostMessage({ ...mount, mood: "dancing" })).toBeNull();
  });

  it("reads each of the contract's inputs", () => {
    expect(readHostMessage({ type: "mood", mood: "calling" })).toEqual({
      type: "mood",
      mood: "calling",
    });
    expect(readHostMessage({ type: "whirl", turns: 2 })).toEqual({ type: "whirl", turns: 2 });
    expect(readHostMessage({ type: "bounce" })).toEqual({ type: "bounce" });
    expect(readHostMessage({ type: "resize", size: 64, pixelRatio: 2 })).toEqual({
      type: "resize",
      size: 64,
      pixelRatio: 2,
    });
    expect(readHostMessage({ type: "motion", reducedMotion: true })).toEqual({
      type: "motion",
      reducedMotion: true,
    });
    expect(readHostMessage({ type: "focus", focused: false })).toEqual({
      type: "focus",
      focused: false,
    });
    expect(readHostMessage({ type: "accent", accent: "#a14907" })).toEqual({
      type: "accent",
      accent: "#a14907",
    });
    expect(readHostMessage({ type: "ping", id: 3 })).toEqual({ type: "ping", id: 3 });
    expect(readHostMessage({ type: "snapshot" })).toEqual({ type: "snapshot" });
  });

  it("ignores anything else", () => {
    expect(readHostMessage(null)).toBeNull();
    expect(readHostMessage("bounce")).toBeNull();
    expect(readHostMessage({ type: "invoke", command: "delete_everything" })).toBeNull();
    expect(readHostMessage({ type: "whirl", turns: "2" })).toBeNull();
    expect(readHostMessage({ type: "whirl", turns: Number.POSITIVE_INFINITY })).toBeNull();
  });
});

describe("readSkinMessage", () => {
  it("reads ready, pong, and errors", () => {
    expect(readSkinMessage({ type: "ready" })).toEqual({ type: "ready" });
    expect(readSkinMessage({ type: "pong", id: 1 })).toEqual({ type: "pong", id: 1 });
    expect(readSkinMessage({ type: "failed", reason: "lost", detail: "WebGL went away" })).toEqual({
      type: "failed",
      reason: "lost",
      detail: "WebGL went away",
    });
  });

  it("reads a picture only as a PNG data URL", () => {
    const picture = { type: "picture", dataUrl: "data:image/png;base64,iVBO", blank: false };
    expect(readSkinMessage(picture)).toEqual(picture);
    expect(readSkinMessage({ ...picture, dataUrl: "https://example.com/x.png" })).toBeNull();
    expect(readSkinMessage({ ...picture, blank: "no" })).toBeNull();
  });

  it("ignores anything else", () => {
    expect(readSkinMessage({ type: "failed", reason: "bored", detail: "" })).toBeNull();
    expect(readSkinMessage({ type: "navigate", to: "https://example.com" })).toBeNull();
    expect(readSkinMessage(undefined)).toBeNull();
  });
});
