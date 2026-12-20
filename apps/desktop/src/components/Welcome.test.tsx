// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import { queryKeys } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { AgentTools } from "../bindings/AgentTools";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Settings } from "../bindings/Settings";
import type { SetupStatus } from "../bindings/SetupStatus";
import type { ToolAuthStatus } from "../bindings/ToolAuthStatus";
import { applyAgentPreference } from "../lib/agentPreference";
import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useDefaultAgentSync } from "../lib/useDefaultAgentSync";
import { SessionsPanel } from "./SessionsPanel";
import { Welcome } from "./Welcome";

vi.mock("./TerminalView", () => ({
  TerminalView: ({ terminalId }: { terminalId: string }) => (
    <div data-testid="terminal-view" data-terminal={terminalId} />
  ),
  terminalSize: () => ({ rows: 12, cols: 80 }),
}));

function makeStatus(overrides: Partial<SetupStatus> = {}): SetupStatus {
  return {
    codex: { path: null, auth: null },
    claude: { path: "/Users/demo/.local/bin/claude", auth: "signed_in" },
    pi: { path: null, auth: null },
    agy: { path: null, auth: null },
    git: "/Library/Developer/CommandLineTools/usr/bin/git",
    gh: { path: "/opt/homebrew/bin/gh", auth: "signed_in" },
    canInstallGh: true,
    ...overrides,
  };
}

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

async function setupBrandNewEnvironment({
  initialStatus,
  setupStatusDelayMs = 0,
}: {
  initialStatus?: Partial<SetupStatus>;
  setupStatusDelayMs?: number;
} = {}) {
  const baseSettings = await mockBackend.settings();
  let settings: Settings = { ...baseSettings, defaultAgent: null };
  let currentStatus = makeStatus({
    codex: { path: null, auth: null },
    claude: { path: null, auth: null },
    pi: { path: null, auth: null },
    agy: { path: null, auth: null },
    ...initialStatus,
  });
  const startupAgents: AgentTools = {
    codex: currentStatus.codex.path,
    claude: currentStatus.claude.path,
    pi: currentStatus.pi.path,
    agy: currentStatus.agy.path,
  };
  const dispatched: Action[] = [];

  const baseDiagnostics = await mockBackend.diagnostics();
  vi.spyOn(backend, "diagnostics").mockImplementation(() =>
    Promise.resolve({
      ...baseDiagnostics,
      tools: { ...baseDiagnostics.tools, ...startupAgents },
    }),
  );
  // agentTools stays at startup state to match Welcome, which only refetches setupStatus.
  vi.spyOn(backend, "agentTools").mockImplementation(() => Promise.resolve({ ...startupAgents }));
  vi.spyOn(backend, "setupStatus").mockImplementation(async () => {
    if (setupStatusDelayMs > 0) {
      await new Promise((resolve) => setTimeout(resolve, setupStatusDelayMs));
    }
    return { ...currentStatus };
  });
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
    install: async (provider: SessionProvider, auth: ToolAuthStatus = "signed_in") => {
      const command = SESSION_PROVIDERS[provider].command;
      currentStatus = {
        ...currentStatus,
        [command]: { path: `/Users/demo/.local/bin/${command}`, auth },
      };
      // Mirror Welcome's useOnboardingSetup().refetch(), which only refreshes setupStatus.
      await act(async () => {
        await client.invalidateQueries({ queryKey: queryKeys.setupStatus });
      });
      await settle();
    },
  };
}

function mountWelcome(
  status: SetupStatus,
  {
    repositories = [],
    onRegisterRepository = () => undefined,
    onNewStream = () => undefined,
  }: {
    repositories?: RepositoryView[];
    onRegisterRepository?: (initialPath?: string) => void;
    onNewStream?: () => void;
  } = {},
) {
  let currentStatus = status;
  vi.spyOn(backend, "setupStatus").mockImplementation(() => Promise.resolve(currentStatus));
  vi.spyOn(backend, "agentTools").mockImplementation(() =>
    Promise.resolve({
      codex: currentStatus.codex.path,
      claude: currentStatus.claude.path,
      pi: currentStatus.pi.path,
      agy: currentStatus.agy.path,
    }),
  );
  vi.spyOn(backend, "runningSetupTerminals").mockResolvedValue([]);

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
    client: viewClient,
    setStatus: async (next: SetupStatus) => {
      currentStatus = next;
      await act(async () => {
        await viewClient.invalidateQueries();
      });
      await settle();
    },
    cleanup: () => {
      act(() => {
        viewRoot.unmount();
      });
      viewClient.clear();
      viewHost.remove();
    },
  };
}

function findButton(container: Element, label: string): HTMLButtonElement {
  const button = [...container.querySelectorAll("button")].find(
    (el) => el.textContent.trim() === label,
  );
  if (!(button instanceof HTMLButtonElement)) {
    throw new Error(`Expected button "${label}" in:\n${container.textContent}`);
  }
  return button;
}

it("keeps Step 1 active and offers sign-in for already-installed agents that are signed out", async () => {
  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "open_setup_terminal") {
      return Promise.resolve({
        type: "setup_terminal_opened",
        terminalId: "term-signin",
        target: action.target,
        command: "claude auth login",
      });
    }
    throw new Error(`Unexpected action ${action.type}`);
  });

  const view = mountWelcome(
    makeStatus({
      claude: { path: "/Users/demo/.local/bin/claude", auth: "signed_out" },
    }),
  );
  await settle();
  try {
    const step1 = view.host.querySelector('section[aria-labelledby="welcome-agents"]');
    expect(step1?.getAttribute("data-state")).toBe("active");

    const claudeCard = view.host.querySelector('article[aria-label="Claude Code"]');
    if (!claudeCard) throw new Error("Expected Claude Code card");
    expect(claudeCard.textContent).toContain("Not signed in");

    const repoStep = view.host.querySelector('section[aria-labelledby="welcome-repository"]');
    if (!repoStep) throw new Error("Expected repository step");
    const chooseFolder = findButton(repoStep, "Choose a folder");
    expect(chooseFolder.disabled).toBe(true);
    expect(chooseFolder.getAttribute("title")).toBe("Sign in to a coding agent first.");

    const signIn = findButton(claudeCard, "Sign in via terminal");
    act(() => {
      signIn.click();
    });
    await settle();

    expect(dispatched).toContainEqual({
      type: "open_setup_terminal",
      target: { kind: "sign_in_agent", agent: "claude_code" },
      rows: 12,
      cols: 80,
    });
    expect(claudeCard.textContent).toContain("claude auth login");
  } finally {
    view.cleanup();
  }
});

it("opens a fresh sign-in terminal instead of telling users to run a newly installed CLI in the install shell", async () => {
  const dispatched: Action[] = [];
  let openedCount = 0;
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "open_setup_terminal") {
      openedCount += 1;
      return Promise.resolve({
        type: "setup_terminal_opened",
        terminalId: `term-${String(openedCount)}`,
        target: action.target,
        command: action.target.kind === "install_agent" ? "curl ..." : "codex login",
      });
    }
    if (action.type === "close_setup_terminal") {
      return Promise.resolve({
        type: "setup_terminal_closed",
        terminalId: action.terminalId,
      });
    }
    throw new Error(`Unexpected action ${action.type}`);
  });

  const view = mountWelcome(
    makeStatus({
      codex: { path: null, auth: null },
      claude: { path: null, auth: null },
    }),
  );
  await settle();
  try {
    const codexCard = view.host.querySelector('article[aria-label="Codex"]');
    if (!codexCard) throw new Error("Expected Codex card");

    act(() => {
      findButton(codexCard, "Install via terminal").click();
    });
    await settle();

    expect(dispatched).toContainEqual({
      type: "open_setup_terminal",
      target: { kind: "install_agent", agent: "codex" },
      rows: 12,
      cols: 80,
    });

    // Installer finishes and Codex binary appears on a fresh login-shell PATH, not yet signed in.
    await view.setStatus(
      makeStatus({
        codex: { path: "/Users/demo/.local/bin/codex", auth: "signed_out" },
        claude: { path: null, auth: null },
      }),
    );

    expect(codexCard.textContent).not.toContain("Run codex to sign in");
    const openSignIn = findButton(codexCard, "Sign in via terminal");
    act(() => {
      openSignIn.click();
    });
    await settle();

    expect(dispatched).toContainEqual({
      type: "close_setup_terminal",
      terminalId: "term-1",
    });
    expect(dispatched).toContainEqual({
      type: "open_setup_terminal",
      target: { kind: "sign_in_agent", agent: "codex" },
      rows: 12,
      cols: 80,
    });
    expect(
      codexCard.querySelector('[data-testid="terminal-view"]')?.getAttribute("data-terminal"),
    ).toBe("term-2");
  } finally {
    view.cleanup();
  }
});

it("surfaces missing Git in Step 2 and blocks choosing a repository until Git is installed", async () => {
  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "open_setup_terminal") {
      return Promise.resolve({
        type: "setup_terminal_opened",
        terminalId: "term-git",
        target: action.target,
        command: "xcode-select --install",
      });
    }
    throw new Error(`Unexpected action ${action.type}`);
  });

  const view = mountWelcome(makeStatus({ git: null }));
  await settle();
  try {
    const repoStep = view.host.querySelector('section[aria-labelledby="welcome-repository"]');
    if (!repoStep) throw new Error("Expected repository step");

    const gitCard = repoStep.querySelector('article[aria-label="Git"]');
    if (!gitCard) throw new Error("Expected Git prerequisite card");
    expect(gitCard.textContent).toContain("Not installed");

    const chooseFolder = findButton(repoStep, "Choose a folder");
    expect(chooseFolder.disabled).toBe(true);
    expect(chooseFolder.getAttribute("title")).toBe("Install Git first.");

    act(() => {
      findButton(gitCard, "Install via terminal").click();
    });
    await settle();
    expect(dispatched).toContainEqual({
      type: "open_setup_terminal",
      target: { kind: "install_git" },
      rows: 12,
      cols: 80,
    });
  } finally {
    view.cleanup();
  }
});

it("surfaces unsigned or missing GitHub CLI without blocking repository setup", async () => {
  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "open_setup_terminal") {
      return Promise.resolve({
        type: "setup_terminal_opened",
        terminalId: "term-gh",
        target: action.target,
        command: action.target.kind === "install_github_cli" ? "brew install gh" : "gh auth login",
      });
    }
    if (action.type === "close_setup_terminal") {
      return Promise.resolve({
        type: "setup_terminal_closed",
        terminalId: action.terminalId,
      });
    }
    throw new Error(`Unexpected action ${action.type}`);
  });

  const view = mountWelcome(
    makeStatus({
      gh: { path: "/opt/homebrew/bin/gh", auth: "signed_out" },
    }),
  );
  await settle();
  try {
    const repoStep = view.host.querySelector('section[aria-labelledby="welcome-repository"]');
    if (!repoStep) throw new Error("Expected repository step");

    const ghCard = repoStep.querySelector('article[aria-label="GitHub CLI"]');
    if (!ghCard) throw new Error("Expected GitHub CLI card");
    expect(ghCard.textContent).toContain("Not signed in");
    expect(ghCard.textContent).toContain(
      "Optional. Needed for GitHub issues, pull requests, GitHub triggers, and GitHub clones without origin/HEAD.",
    );
    expect(ghCard.textContent).not.toContain("local-only");

    expect(repoStep.textContent).toContain("Git repository");
    expect(repoStep.textContent).not.toContain("Local repository");

    // Non-GitHub and local repos stay unblocked even when gh isn't signed in.
    const chooseFolder = findButton(repoStep, "Choose a folder");
    expect(chooseFolder.disabled).toBe(false);

    act(() => {
      findButton(ghCard, "Sign in via terminal").click();
    });
    await settle();
    expect(dispatched).toContainEqual({
      type: "open_setup_terminal",
      target: { kind: "sign_in_github_cli" },
      rows: 12,
      cols: 80,
    });

    act(() => {
      findButton(ghCard, "Close").click();
    });
    await settle();

    // When gh is missing and Homebrew is unavailable, offer Install guide instead of brew.
    await view.setStatus(
      makeStatus({
        gh: { path: null, auth: null },
        canInstallGh: false,
      }),
    );
    const updatedGhCard = repoStep.querySelector('article[aria-label="GitHub CLI"]');
    if (!updatedGhCard) throw new Error("Expected GitHub CLI card when missing");
    expect(updatedGhCard.textContent).toContain("Install guide");
    expect(updatedGhCard.textContent).not.toContain("Install via terminal");
  } finally {
    view.cleanup();
  }
});

it("hides Git and GitHub CLI setup cards when both are ready", async () => {
  const view = mountWelcome(makeStatus());
  await settle();
  try {
    const step1 = view.host.querySelector('section[aria-labelledby="welcome-agents"]');
    expect(step1?.getAttribute("data-state")).toBe("done");

    const repoStep = view.host.querySelector('section[aria-labelledby="welcome-repository"]');
    if (!repoStep) throw new Error("Expected repository step");
    expect(repoStep.querySelector('article[aria-label="Git"]')).toBeNull();
    expect(repoStep.querySelector('article[aria-label="GitHub CLI"]')).toBeNull();
    expect(findButton(repoStep, "Choose a folder").disabled).toBe(false);
  } finally {
    view.cleanup();
  }
});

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

it("prefers a ready/signed-in agent over an earlier signed-out agent when multiple are installed", async () => {
  const env = await setupBrandNewEnvironment({
    initialStatus: {
      codex: { path: "/Users/demo/.local/bin/codex", auth: "signed_out" },
      claude: { path: "/Users/demo/.local/bin/claude", auth: "signed_in" },
    },
    setupStatusDelayMs: 25,
  });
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
  await settle(100);

  expect(env.getSettings().defaultAgent).toBe("claude_code");
  expect(env.dispatched).toEqual([
    {
      type: "set_agent_preference",
      preference: { type: "default_agent", provider: "claude_code" },
    },
  ]);

  const claudeRadio = cardFor("claude_code").querySelector<HTMLButtonElement>('[role="radio"]');
  expect(claudeRadio?.getAttribute("aria-checked")).toBe("true");
  expect(claudeRadio?.textContent).toContain("Default agent");
  expect(cardFor("codex").querySelector('[role="radio"]')).toBeNull();
});

it("shows the default-agent indicator when the selected default agent is installed but signed out", async () => {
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

  await env.install("claude_code", "signed_out");

  expect(env.getSettings().defaultAgent).toBe("claude_code");
  const claudeCard = cardFor("claude_code");
  expect(claudeCard.getAttribute("data-selected")).toBe("true");
  expect(claudeCard.textContent).toContain("Not signed in");
  expect(claudeCard.textContent).toContain("Sign in via terminal");

  const radio = claudeCard.querySelector<HTMLButtonElement>('[role="radio"]');
  expect(radio).not.toBeNull();
  expect(radio?.getAttribute("aria-checked")).toBe("true");
  expect(radio?.disabled).toBe(true);
  expect(radio?.textContent).toContain("Default agent");
});

const NO_AGENT_STATUS = makeStatus({ claude: { path: null, auth: null } });
const CODEX_ONLY_STATUS = makeStatus({
  codex: { path: "/usr/local/bin/codex", auth: "signed_in" },
  claude: { path: null, auth: null },
});

function stepThree(host: HTMLElement) {
  const section = host.querySelector<HTMLElement>("section[aria-labelledby='welcome-stream']");
  const card = section?.querySelector<HTMLElement>(".welcome-card");
  const button = section?.querySelector<HTMLButtonElement>("button");
  if (!section || !card || !button) throw new Error("Expected Welcome step 3 card and button");
  return { section, card, button };
}

it("disables Step 3 until an agent is connected, even if a repository is already added", async () => {
  const repositories = await mockBackend.listRepositories();
  const onNewStream = vi.fn();

  for (const repos of [[], repositories.slice(0, 1)]) {
    const view = mountWelcome(NO_AGENT_STATUS, { repositories: repos, onNewStream });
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

it("disables Step 3 until an installed agent is signed in", async () => {
  const repositories = await mockBackend.listRepositories();
  const onNewStream = vi.fn();

  const view = mountWelcome(
    makeStatus({ claude: { path: "/Users/demo/.local/bin/claude", auth: "signed_out" } }),
    { repositories: repositories.slice(0, 1), onNewStream },
  );
  await settle();
  try {
    const { section, button } = stepThree(view.host);
    expect(section.dataset["state"]).toBe("pending");
    expect(button.disabled).toBe(true);
    expect(button.title).toBe("Sign in to a coding agent first.");
  } finally {
    view.cleanup();
  }
});

it("disables Step 3 until a repository is added once an agent is connected", async () => {
  const onNewStream = vi.fn();

  const view = mountWelcome(CODEX_ONLY_STATUS, { repositories: [], onNewStream });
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
  const repositories = await mockBackend.listRepositories();
  const onNewStream = vi.fn();

  const view = mountWelcome(CODEX_ONLY_STATUS, {
    repositories: repositories.slice(0, 1),
    onNewStream,
  });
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
  const onRegisterRepository = vi.fn<(initialPath?: string) => void>();
  const { cleanup } = mountWelcome(CODEX_ONLY_STATUS, { onRegisterRepository });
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
  const onRegisterRepository = vi.fn<(initialPath?: string) => void>();
  const { cleanup } = mountWelcome(CODEX_ONLY_STATUS, { onRegisterRepository });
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
  const onRegisterRepository = vi.fn<(initialPath?: string) => void>();
  const { cleanup } = mountWelcome(CODEX_ONLY_STATUS, { onRegisterRepository });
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
