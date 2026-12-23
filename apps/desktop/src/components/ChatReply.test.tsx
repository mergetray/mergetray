// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ChatReply } from "./ChatReply";

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let frames: Map<number, FrameRequestCallback>;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  frames = new Map();
  let requested = 0;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    requested += 1;
    frames.set(requested, callback);
    return requested;
  });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => {
    frames.delete(id);
  });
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

const show = (text: string | null) => {
  act(() => {
    root.render(<ChatReply text={text} live first agent="Dingus" />);
  });
};
const play = (now: number) => {
  act(() => {
    const due = [...frames.values()];
    frames.clear();
    for (const run of due) run(now);
  });
};
const typed = () => host.querySelector(".prose")?.textContent ?? "";

it("keeps typing while more text arrives on every frame", () => {
  show(null);
  let text = "";
  for (let frame = 1; frame <= 60; frame += 1) {
    text += "some words ";
    show(text);
    play(frame * 16);
  }
  expect(host.querySelector(".chat-dots")).toBeNull();
  expect(typed().length).toBeGreaterThan(100);
  expect(typed().length).toBeLessThan(text.length);

  for (let frame = 61; frame <= 300; frame += 1) play(frame * 16);
  expect(typed()).toBe(text.trim());
  // Nothing left to type, so nothing left running.
  expect(frames.size).toBe(0);
});

it("stops typing when it leaves the screen", () => {
  show(null);
  show("A reply that is still being typed");
  play(16);
  expect(frames.size).toBe(1);
  act(() => {
    root.render(null);
  });
  expect(frames.size).toBe(0);
});
