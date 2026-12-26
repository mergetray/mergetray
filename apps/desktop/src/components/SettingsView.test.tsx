// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { SettingsView } from "./SettingsView";

it("configures Dingus in his own section, with no switch to turn him on", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <SettingsView
          tab="general"
          onTab={() => undefined}
          onSelectStream={() => undefined}
          onRegisterRepository={() => undefined}
        />
      </QueryClientProvider>,
    );
  });
  try {
    await vi.waitFor(async () => {
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 20));
      });
      expect(host.querySelector('section[aria-labelledby="dingus-heading"]')).not.toBeNull();
    });
    const dingus = host.querySelector('section[aria-labelledby="dingus-heading"]');
    expect(dingus?.textContent).toContain("Oracle agent");
    expect(dingus?.querySelector('[role="switch"]')).toBeNull();
    const alpha = host.querySelector('section[aria-labelledby="alpha-heading"]');
    // Only his voice is early; Dingus himself has no switch.
    const switches = Array.from(
      alpha?.querySelectorAll("label") ?? [],
      (label) => label.textContent,
    );
    expect(switches.filter((text) => text.includes("Dingus") && !text.includes("Voice"))).toEqual(
      [],
    );
    expect(alpha?.textContent).toContain("Voice for Dingus");
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});
