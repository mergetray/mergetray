import { useState } from "react";

import { apiErrorOf } from "../../api";
import {
  pickWorkflowYaml,
  saveWorkflowYaml,
  useDispatch,
  useWorkflowExport,
} from "../../api/queries";
import type { WorkflowId } from "../../bindings/WorkflowId";
import { Button } from "../Button";
import { ErrorNotice } from "../ErrorNotice";
import { Modal } from "../Modal";
import { Notice } from "../Notice";
import { Spinner } from "../Spinner";
import { TextArea } from "../TextArea";

/** Shows a workflow's portable YAML with Copy and Save file actions. */
export function ExportWorkflowDialog({
  workflowId,
  workflowName,
  onClose,
}: {
  workflowId: WorkflowId | null;
  workflowName: string;
  onClose: () => void;
}) {
  if (workflowId === null) return null;
  return (
    <ExportWorkflowModal
      key={workflowId}
      workflowId={workflowId}
      workflowName={workflowName}
      onClose={onClose}
    />
  );
}

function ExportWorkflowModal({
  workflowId,
  workflowName,
  onClose,
}: {
  workflowId: WorkflowId;
  workflowName: string;
  onClose: () => void;
}) {
  const query = useWorkflowExport(workflowId);
  const [copied, setCopied] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [actionError, setActionError] = useState<unknown>(null);

  const yaml = query.data ?? "";
  const canExport = query.data !== undefined && !saving;

  const copy = async () => {
    if (!canExport) return;
    setActionError(null);
    try {
      await navigator.clipboard.writeText(yaml);
      setCopied(true);
      window.setTimeout(() => {
        setCopied(false);
      }, 1500);
    } catch (error) {
      setActionError(error);
    }
  };

  const save = async () => {
    if (!canExport) return;
    setActionError(null);
    setSaved(false);
    setSaving(true);
    try {
      const wrote = await saveWorkflowYaml(workflowId);
      if (wrote) setSaved(true);
    } catch (error) {
      setActionError(error);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open
      onClose={onClose}
      busy={saving}
      title={workflowName ? `Export “${workflowName}”` : "Export workflow"}
      description="Shared steps are embedded so teammates can import this YAML directly."
      size="wide"
      footer={
        <>
          <Button disabled={saving} onClick={onClose}>
            Close
          </Button>
          <Button
            disabled={!canExport}
            onClick={() => {
              void copy();
            }}
          >
            {copied ? "Copied" : "Copy YAML"}
          </Button>
          <Button
            variant="solid"
            className="button-primary"
            loading={saving}
            disabled={!canExport}
            onClick={() => {
              void save();
            }}
          >
            Save file…
          </Button>
        </>
      }
    >
      {query.error && <ErrorNotice error={apiErrorOf(query.error)} />}
      {actionError !== null && <ErrorNotice error={apiErrorOf(actionError)} />}
      {saved && <Notice tone="success">Saved workflow YAML.</Notice>}
      {query.isPending ? (
        <Spinner label="Exporting workflow" />
      ) : (
        <pre className="workflow-definition mono">{yaml}</pre>
      )}
    </Modal>
  );
}

/** Imports a portable workflow YAML file or pasted text as a new draft. */
export function ImportWorkflowDialog({
  open,
  onClose,
  onImported,
}: {
  open: boolean;
  onClose: () => void;
  onImported: (id: WorkflowId) => void;
}) {
  if (!open) return null;
  return <ImportWorkflowModal onClose={onClose} onImported={onImported} />;
}

function ImportWorkflowModal({
  onClose,
  onImported,
}: {
  onClose: () => void;
  onImported: (id: WorkflowId) => void;
}) {
  const [yaml, setYaml] = useState("");
  const [picking, setPicking] = useState(false);
  const [pickError, setPickError] = useState<unknown>(null);
  const dispatch = useDispatch();

  const busy = picking || dispatch.isPending;
  const canImport = yaml.trim() !== "" && !busy;

  const chooseFile = async () => {
    setPickError(null);
    setPicking(true);
    try {
      const picked = await pickWorkflowYaml();
      if (picked !== null) setYaml(picked);
    } catch (error) {
      setPickError(error);
    } finally {
      setPicking(false);
    }
  };

  const submit = () => {
    if (!canImport) return;
    setPickError(null);
    dispatch.mutate(
      { type: "import_workflow", yaml },
      {
        onSuccess: (outcome) => {
          if (outcome.type !== "workflow_saved") return;
          onClose();
          onImported(outcome.workflow.definition.id);
        },
      },
    );
  };

  return (
    <Modal
      open
      onClose={onClose}
      busy={busy}
      title="Import workflow"
      description="Imported workflows open as drafts so you can review and enable them."
      size="wide"
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            className="button-primary"
            loading={dispatch.isPending}
            disabled={!canImport}
            onClick={submit}
          >
            Import
          </Button>
        </>
      }
    >
      {pickError !== null && <ErrorNotice error={apiErrorOf(pickError)} />}
      {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <Button
            loading={picking}
            disabled={busy}
            onClick={() => {
              void chooseFile();
            }}
          >
            Choose YAML file…
          </Button>
          <span className="text-[var(--text-muted)]">Or paste exported workflow YAML below.</span>
        </div>
        <TextArea
          label="Workflow YAML"
          placeholder={"version: 1\nname: Team workflow\n..."}
          value={yaml}
          onChange={setYaml}
          rows={14}
          mono
          spellCheck={false}
          disabled={busy}
        />
      </div>
    </Modal>
  );
}
