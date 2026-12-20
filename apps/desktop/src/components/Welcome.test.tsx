// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import { queryKeys } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { AgentTools } from "../bindings/AgentTools";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Settings } from "../bindings/Settings";
import { applyAgentPreference } from "../lib/agentPreference";
import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useDefaultAgentSync } from "../lib/useDefaultAgentSync";
import { SessionsPanel } from "./SessionsPanel";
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

let host: HTMLDivElement;
let root: Root;
let client: QueryClient;

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  client.clear();
  host.remove();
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

async function settle(ms = 60) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function buttonByText(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
}

function Harness({ children }: { children: React.ReactNode }) {
  useDefaultAgentSync();
  return <>{children}</>;
}

async function setupBrandNewEnvironment() {
  const baseSettings = await mockBackend.settings();
  let settings: Settings = { ...baseSettings, defaultAgent: null };
  let installed: AgentTools = { ...NO_AGENTS };
  const dispatched: Action[] = [];

  const baseDiagnostics = await mockBackend.diagnostics();
  vi.spyOn(backend, "diagnostics").mockImplementation(() =>
    Promise.resolve({
      ...baseDiagnostics,
      tools: { ...baseDiagnostics.tools, ...NO_AGENTS },
    }),
  );
  vi.spyOn(backend, "agentTools").mockImplementation(() => Promise.resolve({ ...installed }));
  vi.spyOn(backend, "settings").mockImplementation(() => Promise.resolve({ ...settings }));
  vi.spyOn(backend, "runningSetupTerminals").mockImplementation(() => Promise.resolve([]));
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "set_agent_preference") {
      settings = applyAgentPreference(settings, action.preference);
      return Promise.resolve({ type: "settings_saved", settings: { ...settings } });
    }
    return mockBackend.dispatch(action);
  });

  return {
    dispatched,
    getSettings: () => settings,
    install: async (provider: SessionProvider) => {
      const command = SESSION_PROVIDERS[provider].command;
      installed = { ...installed, [command]: `/Users/demo/.local/bin/${command}` };
      await act(async () => {
        await client.invalidateQueries({ queryKey: queryKeys.agentTools });
      });
      await settle();
    },
  };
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
  const viewClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const viewHost = document.createElement("div");
  document.body.append(viewHost);
  const viewRoot = createRoot(viewHost);

  act(() => {
    viewRoot.render(
      <QueryClientProvider client={viewClient}>
        <Welcome
          repositories={repositories}
          onRegisterRepository={onRegisterRepository}
          onNewStream={onNewStream}
        />
      </QueryClientProvider>,
    );
  });

  return {
    host: viewHost,
    cleanup: () => {
      act(() => {
        viewRoot.unmount();
      });
      viewClient.clear();
      viewHost.remove();
    },
  };
}

function cardFor(provider: SessionProvider): HTMLElement {
  const name = SESSION_PROVIDERS[provider].name;
  const card = host.querySelector<HTMLElement>(`article[aria-label="${name}"]`);
  if (!card) throw new Error(`Expected Welcome card for ${name}`);
  return card;
}

it("does not mark uninstalled Codex as the default agent when no coding agents are installed", async () => {
  const env = await setupBrandNewEnvironment();
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <Harness>
          <Welcome
            repositories={[]}
            onRegisterRepository={() => undefined}
            onNewStream={() => undefined}
          />
        </Harness>
      </QueryClientProvider>,
    );
  });
  await settle();

  expect(env.dispatched).toEqual([]);
  expect(cardFor("codex").querySelector('[role="radio"]')).toBeNull();
  expect(cardFor("codex").textContent).not.toContain("Default agent");
});

it.each<SessionProvider>(["claude_code", "pi", "antigravity"])(
  "auto-selects newly installed %s as the app default and first session composer agent",
  async (provider) => {
    const env = await setupBrandNewEnvironment();
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <Harness>
            <Welcome
              repositories={[]}
              onRegisterRepository={() => undefined}
              onNewStream={() => undefined}
            />
          </Harness>
        </QueryClientProvider>,
      );
    });
    await settle();

    await env.install(provider);

    expect(env.dispatched).toContainEqual({
      type: "set_agent_preference",
      preference: { type: "default_agent", provider },
    });
    expect(env.getSettings().defaultAgent).toBe(provider);

    const installedRadio = cardFor(provider).querySelector<HTMLButtonElement>('[role="radio"]');
    expect(installedRadio?.getAttribute("aria-checked")).toBe("true");
    expect(installedRadio?.textContent).toContain("Default agent");
    expect(cardFor("codex").querySelector('[role="radio"]')).toBeNull();

    // Open the first session composer on a brand-new stream and confirm it defaults to the installed agent.
    const [repo] = await mockBackend.listRepositories();
    if (!repo) throw new Error("Expected a repository");
    const created = await mockBackend.dispatch({
      type: "create_stream",
      title: "First stream",
      intent: "",
      repositoryId: repo.repository.id,
      parentId: null,
      source: null,
      localCheckout: false,
    });
    if (created.type !== "stream_created") throw new Error("Expected a created stream");
    const detail = await mockBackend.streamDetail(created.stream.id);

    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <Harness>
            <SessionsPanel
              detail={detail}
              selected={{ kind: "latest" }}
              onSelect={() => undefined}
              onFollow={() => undefined}
              onShowComment={() => undefined}
            />
          </Harness>
        </QueryClientProvider>,
      );
    });
    await settle();

    const agentPicker = host.querySelector<HTMLButtonElement>('button[aria-label="Agent"]');
    expect(agentPicker?.textContent).toContain(SESSION_PROVIDERS[provider].name);
  },
);

it("keeps the auto-selected default agent when a second agent is installed later", async () => {
  const env = await setupBrandNewEnvironment();
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <Harness>
          <Welcome
            repositories={[]}
            onRegisterRepository={() => undefined}
            onNewStream={() => undefined}
          />
        </Harness>
      </QueryClientProvider>,
    );
  });
  await settle();

  await env.install("pi");
  expect(env.getSettings().defaultAgent).toBe("pi");

  await env.install("codex");
  expect(env.getSettings().defaultAgent).toBe("pi");
  expect(env.dispatched.filter((action) => action.type === "set_agent_preference")).toHaveLength(1);
  expect(cardFor("pi").querySelector('[role="radio"]')?.getAttribute("aria-checked")).toBe("true");
  expect(cardFor("codex").querySelector('[role="radio"]')?.textContent).toContain("Make default");
});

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
