// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { ChatReply } from "./ChatReply";

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let reduceMotion: boolean;
let frames: Map<number, FrameRequestCallback>;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  reduceMotion = false;
  vi.stubGlobal("matchMedia", () => ({ matches: reduceMotion }));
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
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  act(() => {
    root.unmount();
  });
  host.remove();
  vi.unstubAllGlobals();
});

function show(text: string | null, live = true) {
  act(() => {
    root.render(
      <ChatReply text={text} live={live} first agent="Dingus">
        <button type="button">Copy</button>
      </ChatReply>,
    );
  });
}

function play(now: number) {
  act(() => {
    const due = [...frames.values()];
    frames.clear();
    for (const run of due) run(now);
  });
}

const typed = () => host.querySelector(".prose")?.textContent ?? "";

it("keeps a reply shown with reduced motion whole once motion is back on", () => {
  reduceMotion = true;
  show(null, true);
  expect(host.querySelector(".chat-dots")).not.toBeNull();
  show("All of it", false);
  expect(host.querySelector(".prose")?.textContent).toBe("All of it");

  reduceMotion = false;
  show("All of it", false);
  expect(host.querySelector(".chat-dots")).toBeNull();
  expect(host.querySelector(".prose")?.textContent).toBe("All of it");
  expect(host.querySelector("button")).not.toBeNull();
});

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
