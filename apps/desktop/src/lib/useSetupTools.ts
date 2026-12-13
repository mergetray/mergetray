import { useState } from "react";
import { backend } from "../api";
import { useAgentTools, useDiagnostics } from "../api/queries";
import { withAgents } from "./agentPreference";
import { spoofTools, storedSpoof, storeSpoof, type AgentSpoof } from "./agentSpoof";

export function useSetupTools() {
  const diagnostics = useDiagnostics();
  const agents = useAgentTools();
  const [spoof, setSpoof] = useState(storedSpoof);
  const canSpoof = backend.kind === "mock" || diagnostics.data?.build.kind === "dev";
  const startup = diagnostics.data?.tools;
  const realTools = startup && agents.data && withAgents(startup, agents.data);
  return {
    tools: realTools && (canSpoof ? spoofTools(realTools, spoof) : realTools),
    error: diagnostics.error ?? agents.error,
    refetch: () => void agents.refetch(),
    canSpoof,
    spoof,
    setSpoof: (next: AgentSpoof) => {
      storeSpoof(next);
      setSpoof(next);
    },
  };
}
