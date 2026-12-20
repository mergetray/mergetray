import { useEffect, useRef } from "react";

import { useAgentTools, useDiagnostics, useDispatch, useSettings } from "../api/queries";
import type { SessionProvider } from "../bindings/SessionProvider";
import { initialDefaultAgent, rememberAgent } from "./agentPreference";

/**
 * Keeps the remembered agent in sync with `settings.defaultAgent`, and when no
 * default is saved yet, adopts an installed coding agent as soon as it is
 * detected (at launch or after installing one during onboarding).
 */
export function useDefaultAgentSync() {
  const settings = useSettings();
  const diagnostics = useDiagnostics();
  const agentTools = useAgentTools(settings.data?.defaultAgent === null);
  const { mutate: saveAgent } = useDispatch(undefined, { errorNotice: "global" });
  const attempted = useRef<SessionProvider | null>(null);

  useEffect(() => {
    const current = settings.data;
    if (!current) return;
    if (current.defaultAgent !== null) {
      rememberAgent(current.defaultAgent);
      return;
    }
    const tools = agentTools.data ?? diagnostics.data?.tools;
    if (!tools) return;
    const agent = initialDefaultAgent(tools);
    if (agent === null || attempted.current === agent) return;
    attempted.current = agent;
    rememberAgent(agent);
    saveAgent({
      type: "set_agent_preference",
      preference: { type: "default_agent", provider: agent },
    });
  }, [agentTools.data, diagnostics.data?.tools, saveAgent, settings.data]);
}
