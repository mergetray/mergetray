import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { backend } from "../api";
import { queryKeys, useAgentTools, useDiagnostics, useSetupStatus } from "../api/queries";
import { withAgents } from "./agentPreference";
import {
  spoofSetupStatus,
  spoofTools,
  storedSpoof,
  storeSpoof,
  type AgentSpoof,
} from "./agentSpoof";

export function useSetupTools() {
  const client = useQueryClient();
  const diagnostics = useDiagnostics();
  const agents = useAgentTools();
  const [spoof, setSpoof] = useState(storedSpoof);
  const canSpoof = backend.kind === "mock" || diagnostics.data?.build.kind === "dev";
  const startup = diagnostics.data?.tools;
  const realTools = startup && agents.data && withAgents(startup, agents.data);
  return {
    tools: realTools && (canSpoof ? spoofTools(realTools, spoof) : realTools),
    error: diagnostics.error ?? agents.error,
    refetch: () => {
      void agents.refetch();
      void client.invalidateQueries({ queryKey: queryKeys.setupStatus });
    },
    canSpoof,
    spoof,
    setSpoof: (next: AgentSpoof) => {
      storeSpoof(next);
      setSpoof(next);
    },
  };
}

/** Live onboarding status of coding agents, Git, and GitHub CLI, with dev spoofing. */
export function useOnboardingSetup() {
  const diagnostics = useDiagnostics();
  const setup = useSetupStatus();
  const [spoof, setSpoof] = useState(storedSpoof);
  const canSpoof = backend.kind === "mock" || diagnostics.data?.build.kind === "dev";
  return {
    status: setup.data && (canSpoof ? spoofSetupStatus(setup.data, spoof) : setup.data),
    error: setup.error,
    refetch: () => void setup.refetch(),
    canSpoof,
    spoof,
    setSpoof: (next: AgentSpoof) => {
      storeSpoof(next);
      setSpoof(next);
    },
  };
}
