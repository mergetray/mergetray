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
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Settings } from "../bindings/Settings";
import { applyAgentPreference } from "../lib/agentPreference";
import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useDefaultAgentSync } from "../lib/useDefaultAgentSync";
import { SessionsPanel } from "./SessionsPanel";
import { Welcome } from "./Welcome";

const noAgents: AgentTools = { codex: null, claude: null, pi: null, agy: null };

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
});

async function settle(ms = 60) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function Harness({ children }: { children: React.ReactNode }) {
  useDefaultAgentSync();
  return <>{children}</>;
}

async function setupBrandNewEnvironment() {
  const baseSettings = await mockBackend.settings();
  let settings: Settings = { ...baseSettings, defaultAgent: null };
  let installed: AgentTools = { ...noAgents };
  const dispatched: Action[] = [];

  const baseDiagnostics = await mockBackend.diagnostics();
  vi.spyOn(backend, "diagnostics").mockImplementation(() =>
    Promise.resolve({
      ...baseDiagnostics,
      tools: { ...baseDiagnostics.tools, ...noAgents },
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
