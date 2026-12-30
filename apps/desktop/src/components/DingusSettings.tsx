import { useState } from "react";

import { apiErrorOf } from "../api";
import { useAssistantName, useDingusPrompt, useDispatch, useSettings } from "../api/queries";
import type { DingusPersona } from "../bindings/DingusPersona";
import type { PromptSource } from "../bindings/PromptSource";
import type { Settings } from "../bindings/Settings";
import { Badge, type BadgeTone } from "./Badge";
import { Button } from "./Button";
import { DingusSkinSettings } from "./DingusSkinSettings";
import { Disclosure } from "./Disclosure";
import { ErrorNotice } from "./ErrorNotice";
import { Notice } from "./Notice";
import { OracleSettings } from "./OracleSettings";
import { SettingsGroup } from "./SettingsGroup";
import { TextArea } from "./TextArea";

const sourceLabels: Record<PromptSource, { label: string; tone: BadgeTone }> = {
  default: { label: "Default", tone: "neutral" },
  customized: { label: "Customized", tone: "accent" },
  fixed: { label: "Built in", tone: "muted" },
  learned: { label: "Learned", tone: "success" },
  live: { label: "Live", tone: "warning" },
};

const textBlock =
  "m-0 max-h-[360px] overflow-auto whitespace-pre-wrap rounded-[var(--radius)] bg-[var(--surface-muted)] px-3 py-2.5 font-[var(--font-mono)] text-[11.5px] select-text";

/** Dingus's agent, his persona, how he talks to you, and what he's told. */
export function DingusSettings() {
  const settingsQuery = useSettings();
  const saveSettings = useDispatch();
  const prompt = useDingusPrompt();
  const name = useAssistantName();
  const settings = settingsQuery.data;
  const busy = saveSettings.isPending;

  const change = (next: Settings) => {
    saveSettings.mutate({ type: "set_settings", settings: next });
  };

  return (
    <div className="settings-panel">
      {settingsQuery.isError && <ErrorNotice error={apiErrorOf(settingsQuery.error)} />}
      {saveSettings.isError && <ErrorNotice error={apiErrorOf(saveSettings.error)} />}
      {prompt.isError && <ErrorNotice error={apiErrorOf(prompt.error)} />}
      {settings && (
        <SettingsGroup
          id="dingus-agent-heading"
          title="Agent"
          description={`Oversees your streams, sessions, and workflows. ⌘D shows or hides ${name}.`}
        >
          <OracleSettings settings={settings} disabled={busy} onChange={change} />
        </SettingsGroup>
      )}
      <SettingsGroup
        id="dingus-look-heading"
        title="Look"
        description="Describe a look and an agent makes it. Each version is tried out before you see it."
      >
        <DingusSkinSettings />
      </SettingsGroup>
      {prompt.data && (
        <>
          <SettingsGroup
            id="dingus-persona-heading"
            title="Persona"
            description={`Who ${name} is and how ${name} uses judgment. Applies to the next conversation.`}
          >
            <PersonaEditor persona={prompt.data.persona} />
          </SettingsGroup>
          <SettingsGroup
            id="dingus-style-heading"
            title={`How ${name} talks to you`}
            description="Learned from your tone, never your opinions."
          >
            {prompt.data.style === null ? (
              <p className="text-[var(--text-muted)]">Nothing learned yet.</p>
            ) : (
              <pre className={textBlock}>{prompt.data.style}</pre>
            )}
            <p className="text-xs text-[var(--text-muted)]">
              Kept in the “How they talk” section of the Memory tab, where you can edit it.
            </p>
          </SettingsGroup>
          <SettingsGroup
            id="dingus-prompt-heading"
            title={`What ${name} is told`}
            description="The full prompt a new conversation gets, part by part."
          >
            <Disclosure title="Show the prompt" openStorageKey="dingus-prompt-open">
              <div className="flex flex-col gap-3">
                {prompt.data.parts.map((part) => (
                  <section key={part.title} className="flex flex-col gap-1.5">
                    <div className="flex items-center gap-2">
                      <h3 className="m-0 text-sm font-medium">{part.title}</h3>
                      <Badge tone={sourceLabels[part.source].tone}>
                        {sourceLabels[part.source].label}
                      </Badge>
                    </div>
                    <pre className={textBlock}>{part.text}</pre>
                  </section>
                ))}
              </div>
            </Disclosure>
          </SettingsGroup>
        </>
      )}
    </div>
  );
}

/** Exported for tests. */
export function PersonaEditor({ persona }: { persona: DingusPersona }) {
  const save = useDispatch();
  const [draft, setDraft] = useState<string | null>(null);
  const [showDefault, setShowDefault] = useState(false);
  const busy = save.isPending;

  return (
    <div className="flex flex-col gap-2">
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
      {persona.defaultChanged && (
        <Notice
          tone="warning"
          action={{
            label: showDefault ? "Hide changes" : "View changes",
            onClick: () => {
              setShowDefault(!showDefault);
            },
          }}
        >
          <p>The default persona changed since you customized it.</p>
        </Notice>
      )}
      <div className="flex items-center gap-2">
        <Badge tone={persona.customized ? "accent" : "neutral"}>
          {persona.customized ? "Customized" : "Using the default"}
        </Badge>
        <div className="flex-1" />
        {draft === null && (
          <Button
            size="compact"
            onClick={() => {
              setDraft(persona.text);
            }}
          >
            Edit
          </Button>
        )}
        {persona.customized && (
          <Button
            size="compact"
            disabled={busy}
            onClick={() => {
              save.mutate(
                { type: "reset_dingus_persona" },
                {
                  onSuccess: () => {
                    setDraft(null);
                    setShowDefault(false);
                  },
                },
              );
            }}
          >
            Reset to default
          </Button>
        )}
      </div>
      {draft === null ? (
        <pre className={textBlock}>{persona.text}</pre>
      ) : (
        <form
          className="flex flex-col gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            save.mutate(
              { type: "set_dingus_persona", text: draft },
              {
                onSuccess: () => {
                  setDraft(null);
                },
              },
            );
          }}
        >
          <TextArea
            label="Persona"
            value={draft}
            onChange={setDraft}
            rows={16}
            mono
            autoFocus
            disabled={busy}
          />
          <div className="flex justify-end gap-2">
            <Button
              size="compact"
              disabled={busy}
              onClick={() => {
                setDraft(null);
              }}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              variant="solid"
              size="compact"
              loading={busy}
              disabled={busy || draft.trim() === "" || draft.trim() === persona.text}
            >
              Save
            </Button>
          </div>
        </form>
      )}
      {showDefault && (
        <div className="flex flex-col gap-1.5">
          <h3 className="m-0 text-sm font-medium">Current default</h3>
          <pre className={textBlock}>{persona.defaultText}</pre>
        </div>
      )}
    </div>
  );
}
