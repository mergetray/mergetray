import { useState, type ReactNode } from "react";
import { AppUpdates } from "./AppUpdates";
import { AgentSettings } from "./AgentSettings";
import { ActionLogPanel } from "./ActionLogPanel";
import { SettingsGroup } from "./SettingsGroup";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { apiErrorOf } from "../api";
import {
  useAssistantName,
  useDispatch,
  useLaunchTelemetryStatus,
  useSettings,
} from "../api/queries";
import type { LaunchTelemetryState } from "../api/backend";
import type { Settings } from "../bindings/Settings";
import type { SettingsSection } from "../bindings/SettingsSection";
import type { StreamId } from "../bindings/StreamId";
import type { ColorVision } from "../bindings/ColorVision";
import type { ThemeMode } from "../bindings/ThemeMode";
import type { UpdateChannel } from "../bindings/UpdateChannel";
import { ErrorNotice } from "./ErrorNotice";
import { Field } from "./Field";
import { DingusSettings } from "./DingusSettings";
import { RadioGroup } from "./RadioGroup";
import { Switch } from "./Switch";
import { Select } from "./Select";
import { RepositoriesPanel } from "./RepositoriesPanel";
import { RemoteAccessSettings } from "./RemoteAccessSettings";
import { WorktreesPanel } from "./WorktreesPanel";
import { RunningTerminalsPanel } from "./RunningTerminalsPanel";
import { Tabs } from "./Tabs";
import { useScrolledHead } from "./useScrolledHead";

/** Settings sections still shown here; legacy Triggers and Archived streams redirect in App. */
export type SettingsTab = Exclude<SettingsSection, "triggers" | "completed">;

/** The keyboard shortcuts, with the assistant called `name`. */
const shortcutsFor = (name: string) =>
  ({
    Navigation: [
      ["New stream", "⌘N or ⌃N"],
      ["Quick stream", "⌘⇧N or ⌃⇧N"],
      ["Next stream that needs you", "⌘J"],
      ["Back / forward", "⌘[ / ⌘]"],
      ["Show or hide the sidebar", "⌘B"],
      ["Zoom in / out / actual size", "⌘+ or ⌘= / ⌘- / ⌘0"],
      [`Show or hide ${name} the Oracle`, "⌘D"],
      [`Open or close ${name}'s chat`, "⌘⇧D"],
      ["Search stream titles and intents", "/"],
      ["Open the first stream search result", "Return"],
      ["Find text in the open stream", "⌘F or ⌃F"],
      ["Next / previous find match", "Return / ⇧Return"],
      ["Close find", "Esc"],
      ["Submit the current dialog or form", "⌘↩ or ⌃↩"],
      ["Show or hide Vimium hints", "⌘;"],
      ["Correct a hint / dismiss hints", "Backspace / Esc"],
    ],
    "Sessions and layout": [
      ["Previous / next session", "⌘⇧[ / ⌘⇧]"],
      ["Switch focused tabs", "← / →"],
      ["First / last focused tab", "Home / End"],
      ["Send a prompt / insert a line break", "Return / ⇧Return"],
      ["Choose a command or file in a prompt", "/ or @"],
      ["Navigate prompt options", "↑ / ↓"],
      ["Accept a prompt option / close the picker", "Return or Tab / Esc"],
      ["Accept a suggested prompt / dismiss it", "Tab or → / Esc"],
      ["Resize the focused sidebar divider", "← / →"],
      ["Resize the docked terminal from its divider (hold Shift for larger steps)", "↑ / ↓"],
      ["Post or save a review comment / cancel editing", "⌘↩ or ⌃↩ / Esc"],
      ["Delete a selected workflow step or connection", "Backspace or Delete"],
    ],
    "Rich text editing": [
      ["Bold / italic / underline", "⌘B / ⌘I / ⌘U"],
      ["Inline code / highlight selection", "⌘E / ⌘⇧H"],
      ["Strikethrough", "⌘⇧S or ⌘⇧X"],
      ["Link selected text", "⌘K"],
      ["Undo / redo", "⌘Z / ⌘⇧Z or ⌘Y"],
      ["Select block text, then all blocks", "⌘A, then ⌘A"],
      ["Duplicate a block or selection", "⌘D"],
      ["Move blocks up / down", "⌘⇧↑ / ⌘⇧↓"],
      ["Toggle a task or insert a paragraph after a block", "⌘↩"],
      ["Change block type", "⌘⌥0–6 or ⌘⌥8"],
      ["Open the block menu in an empty paragraph", "/"],
      ["Browse menu / choose / dismiss", "↑ or ↓ / Return or Tab / Esc"],
      ["Indent / outdent a list item", "Tab / ⇧Tab"],
      ["Start a new block / line within text", "Return / ⇧Return"],
      ["Select current block / clear block selection", "Esc / Esc again"],
      ["Move / extend block selection", "↑ or ↓ / ⇧↑ or ⇧↓"],
      ["Edit selected text block / delete selected blocks", "Return / Delete or Backspace"],
      ["Table: next cell / next row (hold Shift to reverse)", "Tab / Return"],
    ],
  }) as const;

const themes: { value: ThemeMode; label: string }[] = [
  { value: "system", label: "System" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

const visions: { value: ColorVision; label: string }[] = [
  { value: "standard", label: "Standard" },
  { value: "red_green", label: "Red-green safe (protanopia, deuteranopia)" },
];

const channels: { value: UpdateChannel; label: string; description: string }[] = [
  { value: "stable", label: "Stable", description: "Releases." },
  {
    value: "preview",
    label: "Preview",
    description: "Builds of main before release. You can’t go back until the next release.",
  },
];

const snoozeDays = [1, 3, 7, 14, 30, 90, 365].map((days) => ({
  value: String(days),
  label: `${String(days)} ${days === 1 ? "day" : "days"}`,
}));
const morningHours = Array.from({ length: 8 }, (_, index) => ({
  value: String(index + 4),
  label: `${String(index + 4)} AM`,
}));

/** `items` with `item` in it or not, keeping the others in order. */
function toggled<T>(items: T[], item: T, on: boolean): T[] {
  const others = items.filter((existing) => existing !== item);
  return on ? [...others, item] : others;
}

interface SettingsViewProps {
  chrome?: ReactNode;
  tab: SettingsTab;
  onTab: (tab: SettingsTab) => void;
  onSelectStream: (id: StreamId) => void;
  onRegisterRepository: () => void;
}

function telemetryStatusNotice(state: LaunchTelemetryState): string | null {
  switch (state.type) {
    case "supported":
      return null;
    case "local_build":
      return "This build never sends usage pings because it is a local or debug build. You can still preview what an official release sends.";
    case "isolated_data_dir":
      return "Off for now: MERGETRAY_DATA_DIR is set, so this run uses an isolated data folder and sends nothing.";
    case "disabled_by_env":
      return `Off for now: ${state.envVar} is set in your environment.`;
  }
}

export function SettingsView({
  chrome = null,
  tab,
  onTab,
  onSelectStream,
  onRegisterRepository,
}: SettingsViewProps) {
  const head = useScrolledHead();
  const name = useAssistantName();
  return (
    <div className="main-content stream-content">
      {/* Stays at the top; casts a shadow below the tabs once the page scrolls. */}
      <div ref={head} className="sticky-head">
        <header className="stream-header" data-tauri-drag-region>
          <div className="page-title-with-chrome">
            {chrome}
            <h1 className="stream-title">Settings</h1>
          </div>
        </header>
        <Tabs
          className="full-bleed-line"
          value={tab}
          onChange={onTab}
          label="Settings"
          size="page"
          items={[
            { value: "general", label: "General" },
            { value: "agents", label: "Agents" },
            { value: "dingus", label: name },
            { value: "repositories", label: "Repositories" },
            { value: "remote-access", label: "Remote access" },
            { value: "worktrees", label: "Worktrees" },
            { value: "terminals", label: "Terminals" },
            { value: "action-log", label: "Action log" },
          ]}
        />
      </div>
      {tab === "general" ? (
        <GeneralSettings />
      ) : tab === "agents" ? (
        <AgentSettings />
      ) : tab === "dingus" ? (
        <DingusSettings />
      ) : tab === "repositories" ? (
        <RepositoriesPanel
          onRegisterRepository={onRegisterRepository}
          onOpenStream={onSelectStream}
        />
      ) : tab === "remote-access" ? (
        <RemoteAccessSettings />
      ) : tab === "worktrees" ? (
        <WorktreesPanel onSelectStream={onSelectStream} />
      ) : tab === "terminals" ? (
        <RunningTerminalsPanel onSelectStream={onSelectStream} />
      ) : (
        <ActionLogPanel onSelectStream={onSelectStream} />
      )}
    </div>
  );
}

function GeneralSettings() {
  const name = useAssistantName();
  const query = useSettings();
  const save = useDispatch();
  const settings = query.data;
  const busy = save.isPending;

  const change = (next: Settings) => {
    save.mutate({ type: "set_settings", settings: next });
  };

  return (
    <div className="settings-panel">
      {query.isError && <ErrorNotice error={apiErrorOf(query.error)} />}
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
      {settings && (
        <>
          <AppUpdates>
            <fieldset disabled={busy}>
              <legend>Channel</legend>
              <RadioGroup
                value={settings.updateChannel}
                onChange={(updateChannel) => {
                  change({ ...settings, updateChannel });
                }}
                options={channels}
                label="Channel"
                disabled={busy}
              />
            </fieldset>
          </AppUpdates>
          <SettingsGroup
            id="appearance-heading"
            title="Appearance"
            description="How MergeTray looks."
          >
            <fieldset disabled={busy}>
              <legend>Theme</legend>
              <RadioGroup
                value={settings.theme}
                onChange={(theme) => {
                  change({ ...settings, theme });
                }}
                options={themes}
                label="Theme"
                disabled={busy}
              />
            </fieldset>
            <fieldset disabled={busy}>
              <legend>Color vision</legend>
              <RadioGroup
                value={settings.colorVision}
                onChange={(colorVision) => {
                  change({ ...settings, colorVision });
                }}
                options={visions}
                label="Color vision"
                disabled={busy}
              />
            </fieldset>
          </SettingsGroup>
          <SettingsGroup
            id="snooze-heading"
            title="Snoozed streams"
            description="When snoozed streams come back."
          >
            {/* Side by side, half the row each. */}
            <div className="flex gap-3">
              <Field label="Tomorrow and next week wake at">
                <Select
                  size="large"
                  fill
                  value={String(settings.snoozeMorningHour)}
                  options={morningHours}
                  label="Tomorrow and next week wake at"
                  disabled={busy}
                  onChange={(value) => {
                    change({ ...settings, snoozeMorningHour: Number(value) });
                  }}
                />
              </Field>
              <Field label="Until new activity wakes after">
                <Select
                  size="large"
                  fill
                  value={String(settings.activitySnoozeDays)}
                  options={snoozeDays}
                  label="Until new activity wakes after"
                  disabled={busy}
                  onChange={(value) => {
                    change({ ...settings, activitySnoozeDays: Number(value) });
                  }}
                />
              </Field>
            </div>
          </SettingsGroup>
          <SettingsGroup
            id="notifications-heading"
            title="Notifications"
            description="When a stream starts to need you."
          >
            <fieldset disabled={busy}>
              <Switch
                checked={settings.notificationsEnabled}
                onChange={(notificationsEnabled) => {
                  change({ ...settings, notificationsEnabled });
                }}
                label="Show notifications"
                disabled={busy}
              />
              <Checkbox
                checked={settings.notificationSound}
                disabled={busy || !settings.notificationsEnabled}
                onChange={(notificationSound) => {
                  change({ ...settings, notificationSound });
                }}
                label="Play a sound"
              />
              <Checkbox
                checked={settings.notifyWhenFocused}
                disabled={busy || !settings.notificationsEnabled}
                onChange={(notifyWhenFocused) => {
                  change({ ...settings, notifyWhenFocused });
                }}
                label="Notify while MergeTray is focused"
              />
            </fieldset>
          </SettingsGroup>
          <SettingsGroup id="privacy-heading" title="Privacy" description="What MergeTray shares.">
            <PrivacySettings settings={settings} busy={busy} onChange={change} />
          </SettingsGroup>
          <SettingsGroup
            id="alpha-heading"
            title="Alpha"
            description="Early features. They may change or go away."
          >
            <div className="flex flex-col gap-1">
              <Switch
                checked={settings.alphaFeatures.includes("expand_build_preview")}
                onChange={(on) => {
                  change({
                    ...settings,
                    alphaFeatures: toggled(settings.alphaFeatures, "expand_build_preview", on),
                  });
                }}
                label="Expand Design"
                disabled={busy}
              />
              <p className="text-[var(--text-muted)]">
                Temporarily hide the sidebar to give the tools more room.
              </p>
            </div>
            <div className="flex flex-col gap-1">
              <Switch
                checked={settings.alphaFeatures.includes("split_attention_by_phase")}
                onChange={(on) => {
                  change({
                    ...settings,
                    alphaFeatures: toggled(settings.alphaFeatures, "split_attention_by_phase", on),
                  });
                }}
                label="Split attention by phase"
                disabled={busy}
              />
              <p className="text-[var(--text-muted)]">
                Split sidebar streams into Planning and Delivery sections.
              </p>
            </div>
            <div className="flex flex-col gap-1">
              <Switch
                checked={settings.alphaFeatures.includes("voice_for_dingus")}
                onChange={(on) => {
                  change({
                    ...settings,
                    alphaFeatures: toggled(settings.alphaFeatures, "voice_for_dingus", on),
                  });
                }}
                label={`Voice for ${name}`}
                disabled={busy}
              />
              <p className="text-[var(--text-muted)]">
                Talk to {name} and hear the answers aloud. Set it up in the {name} tab.
              </p>
            </div>
          </SettingsGroup>
        </>
      )}
      <SettingsGroup
        id="keyboard-heading"
        title="Keyboard shortcuts"
        description="Keys for moving around and editing."
      >
        <p>⌘ Command · ⌃ Control · ⌥ Option · ⇧ Shift · ↩ Return</p>
        {Object.entries(shortcutsFor(name)).map(([group, rows]) => (
          <section key={group}>
            <h3>{group}</h3>
            {group === "Rich text editing" && (
              <p>Control also works in place of Command in the editor.</p>
            )}
            <dl className="settings-shortcuts">
              {rows.map(([action, keys]) => (
                <div key={action}>
                  <dt>{action}</dt>
                  <dd>
                    <kbd>{keys}</kbd>
                  </dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
        <h3>Vimium mode</h3>
        <p>
          Press <kbd>⌘;</kbd> to label the visible buttons, links, fields, and terminal. Type a
          label to click its target or focus a field or terminal. With a dialog open, only its
          controls get labels.
        </p>
        <p>
          Press <kbd>Esc</kbd> or <kbd>⌘;</kbd> again to close the hints. Clicking, scrolling, or
          resizing also closes them.
        </p>
      </SettingsGroup>
    </div>
  );
}

function PrivacySettings({
  settings,
  busy,
  onChange,
}: {
  settings: Settings;
  busy: boolean;
  onChange: (next: Settings) => void;
}) {
  const telemetryStatus = useLaunchTelemetryStatus();
  const [showPayload, setShowPayload] = useState(false);

  const statusNotice = telemetryStatus.data
    ? telemetryStatusNotice(telemetryStatus.data.state)
    : null;

  return (
    <>
      <Switch
        checked={settings.launchTelemetry === "enabled"}
        onChange={(on) => {
          onChange({ ...settings, launchTelemetry: on ? "enabled" : "disabled" });
        }}
        label="Share anonymous usage pings"
        disabled={busy}
      />
      {statusNotice && <p className="text-[var(--text-muted)]">{statusNotice}</p>}
      <p className="text-[var(--text-muted)]">
        On by default in official releases. MergeTray sends a ping on launch (and once every 24
        hours while open) with a randomly generated installation ID and your app version so we can
        count active installs and version adoption.
      </p>
      <p className="text-[var(--text-muted)]">
        No account details, IP addresses, hardware identifiers, or workspace data are stored.
        Turning this off clears your stored installation ID immediately.
      </p>
      <div className="flex flex-wrap items-center gap-4">
        {telemetryStatus.data && (
          <Button
            variant="link"
            className="underline"
            aria-expanded={showPayload}
            onClick={() => {
              setShowPayload((open) => !open);
            }}
          >
            {showPayload ? "Hide what MergeTray sends" : "What MergeTray sends"}
          </Button>
        )}
      </div>
      {showPayload && telemetryStatus.data && (
        <pre className="overflow-x-auto rounded-[var(--radius)] border border-[var(--border)] bg-[var(--surface-muted)] p-3 font-[var(--font-mono)] text-xs text-[var(--text)] select-text">
          {JSON.stringify(telemetryStatus.data.samplePayload, null, 2)}
        </pre>
      )}
    </>
  );
}
