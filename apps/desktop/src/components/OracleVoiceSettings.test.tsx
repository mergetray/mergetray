// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { OracleVoiceConfig } from "../bindings/OracleVoiceConfig";
import { OracleVoiceSettings } from "./OracleVoiceSettings";

vi.mock("../api/queries", () => ({
  useAssistantName: () => "Dingus",
  useVoiceStatus: () => ({
    data: {
      key: "saved",
      available: true,
      voice: "ballad",
      voices: ["ballad", "alloy"],
    },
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
}: {
  initial: OracleVoiceConfig;
  onChange: (config: OracleVoiceConfig) => void;
}) {
  const [config, setConfig] = useState(initial);
  return (
    <QueryClientProvider client={queryClient}>
      <OracleVoiceSettings
        disabled={false}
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
