import hljs from "highlight.js/lib/common";
import { useMemo } from "react";

import { useDispatch } from "../api/queries";
import type { Approval } from "../bindings/Approval";
import type { ApprovalDecision } from "../bindings/ApprovalDecision";
import type { PreviewSetupProposal, ProposedServer } from "../lib/previewSetupProposal";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";
import { Modal } from "./Modal";

/**
 * The setup agent's request to save the servers it found (or to say the
 * repository has nothing to preview), with each command shown as shell.
 * Closing it leaves the request pending; deciding answers the agent.
 */
export function PreviewSetupDialog({
  approval,
  proposal,
  onClose,
}: {
  approval: Approval;
  proposal: PreviewSetupProposal;
  onClose: () => void;
}) {
  const dispatch = useDispatch();
  const pending = (decision: ApprovalDecision) =>
    dispatch.isPending &&
    dispatch.variables.type === "resolve_approval" &&
    dispatch.variables.decision === decision;
  const decide = (decision: ApprovalDecision) => {
    dispatch.mutate({ type: "resolve_approval", approvalId: approval.id, decision });
  };
  const servers = proposal.kind === "servers" ? proposal.servers : [];
  const title =
    proposal.kind === "unavailable"
      ? "Mark the preview unavailable"
      : servers.length === 1
        ? "Save the preview server"
        : `Save ${String(servers.length)} preview servers`;
  const save =
    proposal.kind === "unavailable"
      ? "Mark unavailable"
      : servers.length === 1
        ? "Save server"
        : "Save servers";
  return (
    <Modal
      open
      size="wide"
      title={title}
      description={proposal.repository}
      busy={dispatch.isPending}
      onClose={onClose}
      footer={
        <>
          <Button
            loading={pending("decline")}
            disabled={dispatch.isPending}
            onClick={() => {
              decide("decline");
            }}
          >
            Decline
          </Button>
          <Button
            loading={pending("accept")}
            variant="solid"
            className="button-primary"
            disabled={dispatch.isPending}
            onClick={() => {
              decide("accept");
            }}
          >
            {save}
          </Button>
        </>
      }
    >
      {proposal.kind === "unavailable" ? (
        <div className="preview-setup">
          <p>
            The setup agent didn’t find anything in this repository that runs in a browser or
            simulator. It said:
          </p>
          <blockquote className="preview-setup-reason">{proposal.reason}</blockquote>
          <p className="preview-setup-note">
            The Design tab will say this instead of offering to start a server. You can add a server
            yourself in repository settings.
          </p>
        </div>
      ) : (
        <div className="preview-setup">
          <p>
            {servers.length === 1
              ? "The setup agent worked out how to run this repository. Starting the preview runs this command in the stream’s worktree and opens the address it prints."
              : "The setup agent worked out how to run this repository. Each server gets its own start button and runs its command in the stream’s worktree."}
          </p>
          <ul className="preview-setup-servers" aria-label="Servers">
            {servers.map((server, index) => (
              <ServerCommands key={`${String(index)} ${server.name}`} server={server} />
            ))}
          </ul>
          <p className="preview-setup-note">
            {replaced(proposal.previousServers)}Every stream in this repository uses{" "}
            {servers.length === 1 ? "it" : "them"}. You can change{" "}
            {servers.length === 1 ? "it" : "them"} later in repository settings.
          </p>
        </div>
      )}
    </Modal>
  );
}

function replaced(previous: readonly ProposedServer[]): string {
  const [only] = previous;
  if (only === undefined) return "";
  return previous.length === 1
    ? `Replaces the saved ${only.name} server. `
    : `Replaces ${String(previous.length)} saved servers. `;
}

function ServerCommands({ server }: { server: ProposedServer }) {
  return (
    <li className="preview-setup-block">
      <ShellCommand label={server.name} command={server.command} what="command" />
      {server.teardownCommand !== "" && (
        <ShellCommand label="Teardown" command={server.teardownCommand} what="teardown command" />
      )}
    </li>
  );
}

function ShellCommand({ label, command, what }: { label: string; command: string; what: string }) {
  const highlighted = useMemo(
    () => hljs.highlight(command, { language: "bash", ignoreIllegals: true }).value,
    [command],
  );
  return (
    <>
      <div className="preview-setup-block-head">
        <span>{label}</span>
        <CopyButton text={command} what={what} />
      </div>
      <pre className="prose-code">
        {/* highlight.js escapes source text and adds only its own token markup. */}
        <code className="preview-setup-command" dangerouslySetInnerHTML={{ __html: highlighted }} />
      </pre>
    </>
  );
}
