import type { AgentTools } from "../bindings/AgentTools";
import type { SessionProvider } from "../bindings/SessionProvider";
import { AntigravityIcon, ChatIcon, LayersIcon, TerminalIcon } from "../components/Icons";

interface ProviderMetadata {
  name: string;
  initials: string;
  icon: typeof TerminalIcon;
  subscription: string;
  command: keyof AgentTools;
  signInCommand: string;
  setupUrl: string;
}

// Declaration order is the display order and installed-agent fallback priority.
export const SESSION_PROVIDERS = {
  codex: {
    id: "codex",
    initials: "CX",
    name: "Codex",
    icon: TerminalIcon,
    subscription: "Uses your ChatGPT subscription.",
    command: "codex",
    signInCommand: "codex login",
    setupUrl: "https://developers.openai.com/codex/cli/",
  },
  claude_code: {
    id: "claude_code",
    initials: "CC",
    name: "Claude Code",
    icon: ChatIcon,
    subscription: "Uses your Claude subscription.",
    command: "claude",
    signInCommand: "claude auth login",
    setupUrl: "https://code.claude.com/docs/en/quickstart",
  },
  pi: {
    id: "pi",
    initials: "PI",
    name: "Pi",
    icon: LayersIcon,
    subscription: "Uses the model providers you set up for it.",
    command: "pi",
    signInCommand: "pi",
    setupUrl: "https://pi.dev",
  },
  antigravity: {
    id: "antigravity",
    initials: "AG",
    name: "Antigravity",
    icon: AntigravityIcon,
    subscription: "Uses your Google sign-in from Antigravity CLI.",
    command: "agy",
    signInCommand: "agy login",
    setupUrl: "https://antigravity.google/docs/cli/acp/",
  },
} satisfies { [Provider in SessionProvider]: ProviderMetadata & { id: Provider } };

export const AGENTS = Object.values(SESSION_PROVIDERS);
export const AGENT_OPTIONS = AGENTS.map(({ id, name }) => ({ value: id, label: name }));
export type Agent = (typeof AGENTS)[number];
