import type { ApprovalLevel } from "../bindings/ApprovalLevel";
import type { SessionProvider } from "../bindings/SessionProvider";
import { readStored, writeStored } from "./storage";

export const approvalOptions: Record<
  SessionProvider,
  readonly { value: ApprovalLevel; label: string }[]
> = {
  claude_code: [
    { value: "claude_manual", label: "Manual" },
    { value: "claude_accept_edits", label: "Accept edits" },
    { value: "claude_auto", label: "Auto" },
    { value: "claude_plan", label: "Plan" },
  ],
  codex: [
    { value: "codex_read_only", label: "Read only" },
    { value: "codex_ask", label: "Ask for changes" },
    { value: "codex_auto", label: "Auto in workspace" },
    { value: "codex_full_access", label: "Full access" },
  ],
  antigravity: [
    { value: "antigravity_default", label: "Default" },
    { value: "antigravity_accept_edits", label: "Accept edits" },
    { value: "antigravity_auto", label: "Auto" },
    { value: "antigravity_full_access", label: "Full access" },
    { value: "antigravity_plan", label: "Plan" },
  ],
  pi: [
    { value: "pi_ask_commands", label: "Ask before commands" },
    { value: "pi_ask_outside", label: "Ask outside folder" },
  ],
};

export const defaultApproval: Record<SessionProvider, ApprovalLevel> = {
  claude_code: "claude_auto",
  codex: "codex_auto",
  pi: "pi_ask_outside",
  antigravity: "antigravity_auto",
};

const approvalKey = (provider: SessionProvider) => `mergetray.newSession.${provider}.approvalLevel`;

export function rememberedApproval(provider: SessionProvider): ApprovalLevel | undefined {
  const stored = readStored(approvalKey(provider));
  return approvalOptions[provider].find(({ value }) => value === stored)?.value;
}

export function rememberApproval(provider: SessionProvider, level: ApprovalLevel | undefined) {
  if (level !== undefined) writeStored(approvalKey(provider), level);
}
