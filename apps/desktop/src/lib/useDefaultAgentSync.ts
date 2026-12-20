import { useEffect, useRef } from "react";

import { useDiagnostics, useDispatch, useSettings, useSetupStatus } from "../api/queries";
import type { SessionProvider } from "../bindings/SessionProvider";
import { initialDefaultAgent, rememberAgent } from "./agentPreference";

/**
 * Keeps the remembered agent in sync with `settings.defaultAgent`, and when no
 * default is saved yet, adopts an installed coding agent as soon as setup status
 * detects one (preferring ready/signed-in agents over signed-out ones).
 */
export function useDefaultAgentSync() {
  const settings = useSettings();
  const diagnostics = useDiagnostics();
  const setupStatus = useSetupStatus(settings.data?.defaultAgent === null);
  const { mutate: saveAgent } = useDispatch(undefined, { errorNotice: "global" });
  const attempted = useRef<SessionProvider | null>(null);

  useEffect(() => {
    const current = settings.data;
    if (!current) return;
    if (current.defaultAgent !== null) {
      rememberAgent(current.defaultAgent);
      return;
    }
    const tools = setupStatus.data ?? (setupStatus.isError ? diagnostics.data?.tools : undefined);
    if (!tools) return;
    const agent = initialDefaultAgent(tools);
    if (agent === null || attempted.current === agent) return;
    attempted.current = agent;
    rememberAgent(agent);
    saveAgent({
      type: "set_agent_preference",
      preference: { type: "default_agent", provider: agent },
    });
  }, [diagnostics.data?.tools, saveAgent, settings.data, setupStatus.data, setupStatus.isError]);
}
