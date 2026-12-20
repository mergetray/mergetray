// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { AgentTools } from "../bindings/AgentTools";
import type { RepositoryView } from "../bindings/RepositoryView";
import { Welcome } from "./Welcome";

const NO_AGENTS: AgentTools = {
  codex: null,
  claude: null,
  pi: null,
  agy: null,
};

const CODEX_ONLY: AgentTools = {
  codex: "/usr/local/bin/codex",
  claude: null,
  pi: null,
  agy: null,
};

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function stubSetup(agents: AgentTools) {
  const [diagnostics, settings] = await Promise.all([
    mockBackend.diagnostics(),
    mockBackend.settings(),
  ]);
  vi.spyOn(backend, "diagnostics").mockResolvedValue(diagnostics);
  vi.spyOn(backend, "settings").mockResolvedValue(settings);
  vi.spyOn(backend, "agentTools").mockResolvedValue(agents);
  vi.spyOn(backend, "runningSetupTerminals").mockResolvedValue([]);
}

async function settle(ms = 20) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function buttonByText(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
}

function mountWelcome({
  repositories = [],
  onRegisterRepository = () => undefined,
  onNewStream = () => undefined,
}: {
  repositories?: RepositoryView[];
  onRegisterRepository?: (initialPath?: string) => void;
  onNewStream?: () => void;
}) {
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
          onNewStream={onNewStream}
        />
      </QueryClientProvider>,
    );
  });

  return {
    host,
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
      host.remove();
    },
  };
}

function stepThree(host: HTMLElement) {
  const section = host.querySelector<HTMLElement>("section[aria-labelledby='welcome-stream']");
  const card = section?.querySelector<HTMLElement>(".welcome-card");
  const button = section?.querySelector<HTMLButtonElement>("button");
  if (!section || !card || !button) throw new Error("Expected Welcome step 3 card and button");
  return { section, card, button };
}

it("disables Step 3 until an agent is connected, even if a repository is already added", async () => {
  await stubSetup(NO_AGENTS);
  const repositories = await mockBackend.listRepositories();
  const onNewStream = vi.fn();

  for (const repos of [[], repositories.slice(0, 1)]) {
    const view = mountWelcome({ repositories: repos, onNewStream });
    await settle();
    try {
      const { section, card, button } = stepThree(view.host);
      expect(section.dataset["state"]).toBe("pending");
      expect(card.dataset["disabled"]).toBe("true");
      expect(button.disabled).toBe(true);
      expect(button.title).toBe("Connect a coding agent first.");

      act(() => {
        button.click();
      });
      expect(onNewStream).not.toHaveBeenCalled();
    } finally {
      view.cleanup();
    }
  }
});

it("disables Step 3 until a repository is added once an agent is connected", async () => {
  await stubSetup(CODEX_ONLY);
  const onNewStream = vi.fn();

  const view = mountWelcome({ repositories: [], onNewStream });
  await settle();
  try {
    const { section, card, button } = stepThree(view.host);
    expect(section.dataset["state"]).toBe("pending");
    expect(card.dataset["disabled"]).toBe("true");
    expect(button.disabled).toBe(true);
    expect(button.title).toBe("Add a repository first.");

    act(() => {
      button.click();
    });
    expect(onNewStream).not.toHaveBeenCalled();
  } finally {
    view.cleanup();
  }
});

it("enables Step 3 once an agent and repository are ready, with copy matching stream creation", async () => {
  await stubSetup(CODEX_ONLY);
  const repositories = await mockBackend.listRepositories();
  const onNewStream = vi.fn();

  const view = mountWelcome({ repositories: repositories.slice(0, 1), onNewStream });
  await settle();
  try {
    const { section, card, button } = stepThree(view.host);
    expect(section.dataset["state"]).toBe("active");
    expect(card.dataset["disabled"]).toBe("false");
    expect(button.disabled).toBe(false);
    expect(button.title).toBe("");
    expect(button.textContent.trim()).toBe("New stream");
    expect(card.querySelector(".welcome-card-body p")?.textContent).toBe(
      "Opens a new stream to name the work, write context, or link a GitHub issue.",
    );

    act(() => {
      button.click();
    });
    expect(onNewStream).toHaveBeenCalledTimes(1);
  } finally {
    view.cleanup();
  }
});

it("opens the folder picker directly from Choose a folder and forwards the chosen path", async () => {
  const pickFolder = vi.spyOn(backend, "pickFolder").mockResolvedValue("/Users/dev/code/app");
  await stubSetup(CODEX_ONLY);
  const onRegisterRepository = vi.fn<(initialPath?: string) => void>();
  const { cleanup } = mountWelcome({ onRegisterRepository });
  await settle();
  try {
    const button = buttonByText("Choose a folder");
    expect(button).toBeDefined();
    expect(button?.disabled).toBe(false);

    act(() => {
      button?.click();
    });
    await settle(40);

    expect(pickFolder).toHaveBeenCalledTimes(1);
    expect(onRegisterRepository).toHaveBeenCalledWith("/Users/dev/code/app");
  } finally {
    cleanup();
  }
});

it("does nothing when the folder picker is cancelled", async () => {
  const pickFolder = vi.spyOn(backend, "pickFolder").mockResolvedValue(null);
  await stubSetup(CODEX_ONLY);
  const onRegisterRepository = vi.fn<(initialPath?: string) => void>();
  const { cleanup } = mountWelcome({ onRegisterRepository });
  await settle();
  try {
    act(() => {
      buttonByText("Choose a folder")?.click();
    });
    await settle(40);

    expect(pickFolder).toHaveBeenCalledTimes(1);
    expect(onRegisterRepository).not.toHaveBeenCalled();
  } finally {
    cleanup();
  }
});

it("shows picker errors with a manual path fallback", async () => {
  vi.spyOn(backend, "pickFolder").mockRejectedValue(new Error("Dialog unavailable"));
  await stubSetup(CODEX_ONLY);
  const onRegisterRepository = vi.fn<(initialPath?: string) => void>();
  const { cleanup } = mountWelcome({ onRegisterRepository });
  await settle();
  try {
    act(() => {
      buttonByText("Choose a folder")?.click();
    });
    await settle(40);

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
