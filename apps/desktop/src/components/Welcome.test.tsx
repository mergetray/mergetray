// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import type { Action } from "../bindings/Action";
import type { SetupStatus } from "../bindings/SetupStatus";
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

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function settle(ms = 40) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function mountWelcome(status: SetupStatus) {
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

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <Welcome
          repositories={[]}
          onRegisterRepository={() => undefined}
          onNewStream={() => undefined}
        />
      </QueryClientProvider>,
    );
  });

  return {
    host,
    client,
    setStatus: async (next: SetupStatus) => {
      currentStatus = next;
      await act(async () => {
        await client.invalidateQueries();
      });
      await settle();
    },
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
      host.remove();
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

it("surfaces unsigned or missing GitHub CLI without blocking local-only repository setup", async () => {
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

    // Local-only repos stay unblocked even when gh isn't signed in.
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
