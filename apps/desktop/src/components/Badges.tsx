import type { RepositoryHealth } from "../bindings/RepositoryHealth";
import { Badge } from "./Badge";

const HEALTH_LABEL: Record<RepositoryHealth, string> = {
  ok: "Folder found",
  clone_missing: "Folder missing",
  not_a_repository: "Not a git repository",
};

export function HealthBadge({ health }: { health: RepositoryHealth }) {
  return <Badge tone={health === "ok" ? "success" : "danger"}>{HEALTH_LABEL[health]}</Badge>;
}
