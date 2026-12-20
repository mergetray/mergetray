// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { RepositoryView } from "../bindings/RepositoryView";
import { Welcome } from "./Welcome";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function flush(ms = 40) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function buttonByText(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
}

async function mountWelcome(repositories: RepositoryView[] = []) {
  const diagnostics = await mockBackend.diagnostics();
  const tools = await mockBackend.agentTools();
  const settings = await mockBackend.settings();
  vi.spyOn(backend, "diagnostics").mockResolvedValue(diagnostics);
  vi.spyOn(backend, "agentTools").mockResolvedValue(tools);
  vi.spyOn(backend, "settings").mockResolvedValue(settings);
  vi.spyOn(backend, "runningSetupTerminals").mockResolvedValue([]);

  const onRegisterRepository = vi.fn<(initialPath?: string) => void>();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <Welcome
          repositories={repositories}
          onRegisterRepository={onRegisterRepository}
          onNewStream={() => undefined}
        />
      </QueryClientProvider>,
    );
  });
  await flush();
  return {
    onRegisterRepository,
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
      host.remove();
    },
  };
}

it("opens the folder picker directly from Choose a folder and forwards the chosen path", async () => {
  const pickFolder = vi.spyOn(backend, "pickFolder").mockResolvedValue("/Users/dev/code/app");
  const { onRegisterRepository, cleanup } = await mountWelcome();
  try {
    const button = buttonByText("Choose a folder");
    expect(button).toBeDefined();
    expect(button?.disabled).toBe(false);

    act(() => {
      button?.click();
    });
    await flush();

    expect(pickFolder).toHaveBeenCalledTimes(1);
    expect(onRegisterRepository).toHaveBeenCalledWith("/Users/dev/code/app");
  } finally {
    cleanup();
  }
});

it("does nothing when the folder picker is cancelled", async () => {
  const pickFolder = vi.spyOn(backend, "pickFolder").mockResolvedValue(null);
  const { onRegisterRepository, cleanup } = await mountWelcome();
  try {
    act(() => {
      buttonByText("Choose a folder")?.click();
    });
    await flush();

    expect(pickFolder).toHaveBeenCalledTimes(1);
    expect(onRegisterRepository).not.toHaveBeenCalled();
  } finally {
    cleanup();
  }
});

it("shows picker errors with a manual path fallback", async () => {
  vi.spyOn(backend, "pickFolder").mockRejectedValue(new Error("Dialog unavailable"));
  const { onRegisterRepository, cleanup } = await mountWelcome();
  try {
    act(() => {
      buttonByText("Choose a folder")?.click();
    });
    await flush();

    expect(document.body.textContent).toContain("Dialog unavailable");
    expect(onRegisterRepository).not.toHaveBeenCalled();

    act(() => {
      buttonByText("Enter path manually")?.click();
    });
    expect(onRegisterRepository).toHaveBeenCalledWith();
  } finally {
    cleanup();
  }
});
