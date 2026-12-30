// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { OracleVoiceConfig } from "../bindings/OracleVoiceConfig";
import { requestSettingsFocus } from "../lib/settingsFocus";
import { OracleVoiceSettings } from "./OracleVoiceSettings";

const voiceKey = vi.hoisted((): { current: "saved" | "missing" } => ({ current: "saved" }));

const voiceLoaded = vi.hoisted(() => ({ current: true }));

vi.mock("../api/queries", () => ({
  useAssistantName: () => "Dingus",
  useVoiceStatus: () => ({
    data: voiceLoaded.current
      ? {
          key: voiceKey.current,
          available: true,
          voice: "ballad",
          voices: ["ballad", "alloy"],
        }
      : undefined,
    isError: false,
    error: null,
  }),
  useDispatch: () => ({
    mutate: vi.fn(),
    isPending: false,
    isError: false,
    error: null,
  }),
}));

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;

function Harness({
  initial,
  onChange,
  disabled = false,
}: {
  initial: OracleVoiceConfig;
  onChange: (config: OracleVoiceConfig) => void;
  disabled?: boolean;
}) {
  const [config, setConfig] = useState(initial);
  return (
    <QueryClientProvider client={queryClient}>
      <OracleVoiceSettings
        disabled={disabled}
        config={config}
        onChange={(next) => {
          setConfig(next);
          onChange(next);
        }}
      />
    </QueryClientProvider>
  );
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"]) {
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
  }
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  voiceKey.current = "saved";
  voiceLoaded.current = true;
  act(() => {
    root.unmount();
  });
  queryClient.clear();
  host.remove();
});

it("shows and updates the pause before sending preset", async () => {
  const onChange = vi.fn<(config: OracleVoiceConfig) => void>();
  act(() => {
    root.render(
      <Harness
        initial={{
          mode: "off",
          provider: null,
          model: null,
          voice: "ballad",
          speedPercent: 100,
          pause: "balanced",
        }}
        onChange={onChange}
      />,
    );
  });

  const label = [...host.querySelectorAll("label")].find(
    (candidate) => candidate.textContent.trim() === "Pause before sending",
  );
  const trigger = label?.parentElement?.querySelector<HTMLButtonElement>("button");
  expect(trigger).not.toBeNull();
  expect(trigger?.textContent).toContain("Balanced");
  expect(host.textContent).toContain("1.5 s");
  expect(host.textContent).toContain("4.5 s");

  await act(async () => {
    trigger?.click();
    await Promise.resolve();
  });
  const patient = [...host.querySelectorAll<HTMLElement>('[role="option"]')].find(
    (option) => option.textContent.trim() === "Patient",
  );
  expect(patient).toBeDefined();
  await act(async () => {
    patient?.click();
    await Promise.resolve();
  });

  expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ pause: "patient" }));
  expect(host.textContent).toContain("2.5 s");
  expect(host.textContent).toContain("6 s");
});

it("brings the voice section into view and focuses the key field when asked", () => {
  voiceKey.current = "missing";
  const scrolled = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    configurable: true,
    value: scrolled,
  });
  requestSettingsFocus("openai-key");
  act(() => {
    root.render(
      <Harness
        initial={{
          mode: "off",
          provider: null,
          model: null,
          voice: null,
          speedPercent: 100,
          pause: "balanced",
        }}
        onChange={() => undefined}
      />,
    );
  });
  const input = host.querySelector('input[type="password"]');
  expect(input).not.toBeNull();
  expect(document.activeElement).toBe(input);
  expect(scrolled).toHaveBeenCalled();
  expect(host.textContent).toContain("OpenAI");

  // Asked once: showing the settings again leaves focus alone.
  act(() => {
    root.unmount();
  });
  root = createRoot(host);
  scrolled.mockClear();
  act(() => {
    root.render(
      <Harness
        initial={{
          mode: "off",
          provider: null,
          model: null,
          voice: null,
          speedPercent: 100,
          pause: "balanced",
        }}
        onChange={() => undefined}
      />,
    );
  });
  expect(scrolled).not.toHaveBeenCalled();
});

const NO_VOICE: OracleVoiceConfig = {
  mode: "off",
  provider: null,
  model: null,
  voice: null,
  speedPercent: 100,
  pause: "balanced",
};

it("waits while the voice section is disabled, then focuses the key field once it enables", () => {
  voiceKey.current = "missing";
  const scrolled = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    configurable: true,
    value: scrolled,
  });
  requestSettingsFocus("openai-key");
  act(() => {
    root.render(<Harness initial={NO_VOICE} onChange={() => undefined} disabled />);
  });
  expect(scrolled).not.toHaveBeenCalled();
  expect(document.activeElement).not.toBe(host.querySelector('input[type="password"]'));

  act(() => {
    root.render(<Harness initial={NO_VOICE} onChange={() => undefined} />);
  });
  expect(scrolled).toHaveBeenCalledTimes(1);
  expect(document.activeElement).toBe(host.querySelector('input[type="password"]'));

  // Handled once: toggling again leaves things alone.
  scrolled.mockClear();
  act(() => {
    root.render(<Harness initial={NO_VOICE} onChange={() => undefined} disabled />);
  });
  act(() => {
    root.render(<Harness initial={NO_VOICE} onChange={() => undefined} />);
  });
  expect(scrolled).not.toHaveBeenCalled();
});

it("drops the request when Settings closes before the voice status loads", async () => {
  voiceKey.current = "missing";
  voiceLoaded.current = false;
  const scrolled = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    configurable: true,
    value: scrolled,
  });
  requestSettingsFocus("openai-key");
  act(() => {
    root.render(<Harness initial={NO_VOICE} onChange={() => undefined} />);
  });
  expect(scrolled).not.toHaveBeenCalled();

  await act(async () => {
    root.unmount();
    await Promise.resolve();
  });
  root = createRoot(host);
  voiceLoaded.current = true;
  act(() => {
    root.render(<Harness initial={NO_VOICE} onChange={() => undefined} />);
  });
  expect(scrolled).not.toHaveBeenCalled();
  expect(document.activeElement).not.toBe(host.querySelector('input[type="password"]'));
});
