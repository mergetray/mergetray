// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import { StreamDeviceProvider } from "../api/queries";
import { EnvironmentCard } from "./EnvironmentCard";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function sampleDetailWithEnvironment() {
  const streams = await mockBackend.listStreams();
  for (const summary of streams) {
    const detail = await mockBackend.streamDetail(summary.stream.id);
    if (detail.environment?.health.state === "ready") return detail;
  }
  throw new Error("Expected a mock stream with a ready environment");
}

it("shows Open in Finder on local streams and hides it on remote streams", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const detail = await sampleDetailWithEnvironment();
  const host = document.createElement("div");
  const root = createRoot(host);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <StreamDeviceProvider deviceId={undefined}>
            <EnvironmentCard detail={detail} onOpenTerminal={vi.fn()} />
          </StreamDeviceProvider>
        </QueryClientProvider>,
      );
    });
    expect(host.querySelector('button[aria-label="Open in Finder"]')).not.toBeNull();
    expect(host.querySelector('button[aria-label="Copy path"]')).not.toBeNull();

    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <StreamDeviceProvider deviceId="dev-studio">
            <EnvironmentCard detail={detail} onOpenTerminal={vi.fn()} />
          </StreamDeviceProvider>
        </QueryClientProvider>,
      );
    });
    expect(host.querySelector('button[aria-label="Open in Finder"]')).toBeNull();
    // Copying the remote path remains available.
    expect(host.querySelector('button[aria-label="Copy path"]')).not.toBeNull();
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
