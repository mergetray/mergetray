import type { SessionProvider } from "../bindings/SessionProvider";

/** Add recovery guidance only when the provider's error identifies the cause. */
export function sessionFailureHelp(provider: SessionProvider, error: string) {
  if (provider !== "claude_code") return undefined;
  const message = error.toLowerCase();
  if (message.includes("oauth session expired and could not be refreshed")) {
    return {
      title: "Claude Code needs you to sign in again",
      explanation:
        "Claude Code’s saved login expired, and Claude Code could not renew it. MergeTray cannot renew this login for you. The error does not say why renewal failed.",
      recovery:
        "On this Mac, open Terminal and run claude auth login. Complete sign-in in your browser, then send another message to continue a conversation. For a failed task, run the task or automation again to get a new result. If sign-in fails, run claude auth status in Terminal and check the error there.",
    };
  }
  if (!message.includes("not logged in") && !message.includes("failed to authenticate")) {
    return undefined;
  }
  return {
    title: "Claude Code isn’t signed in",
    explanation: "/login doesn’t work in MergeTray, so sign in from a terminal instead.",
    recovery:
      "On the computer running this stream, open a terminal and run claude auth login. Finish signing in in your browser, then send your message again. For a failed task, run the task or automation again.",
  };
}
