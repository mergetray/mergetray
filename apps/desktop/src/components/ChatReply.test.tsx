// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { ChatReply } from "./ChatReply";

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let reduceMotion: boolean;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("matchMedia", () => ({ matches: reduceMotion }));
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

function show(text: string | null, live: boolean) {
  act(() => {
    root.render(
      <ChatReply text={text} live={live} first agent="Dingus">
        <button type="button">Copy</button>
      </ChatReply>,
    );
  });
}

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
