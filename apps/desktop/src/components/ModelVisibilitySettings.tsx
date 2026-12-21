import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useState } from "react";
import { apiErrorOf } from "../api";
import { useModels } from "../api/queries";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Settings } from "../bindings/Settings";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { ErrorNotice } from "./ErrorNotice";
import { RadioGroup } from "./RadioGroup";
import { TextInput } from "./TextInput";

/** Catalogs longer than this get a search field. */
const SEARCH_FROM = 8;

/** Which of an agent's models appear in model menus: all of them, or a chosen few. */
export function ModelVisibilitySettings({
  provider,
  settings,
  disabled,
  onChange,
}: {
  provider: SessionProvider;
  settings: Settings;
  disabled: boolean;
  onChange: (models: string[] | null) => void;
}) {
  const models = useModels(provider);
  const [search, setSearch] = useState("");
  // A failed recheck keeps the list it already had.
  if (models.isLoadingError) return <ErrorNotice error={apiErrorOf(models.error)} />;
  if (!models.data) return <p className="text-[var(--text-muted)]">Loading models…</p>;
  const catalog = models.data;
  const selection = settings.modelSelections.find((entry) => entry.provider === provider);
  const hidden = new Set(
    settings.hiddenModels
      .filter((entry) => entry.provider === provider)
      .map((entry) => entry.model),
  );
  const selected =
    selection?.models ?? catalog.filter((model) => !hidden.has(model.id)).map((model) => model.id);
  const allModels = selection === undefined && hidden.size === 0;
  const query = search.trim().toLowerCase();
  const choices = [
    ...selected
      .filter((id) => !catalog.some((model) => model.id === id))
      .map((id) => ({ id, displayName: id })),
    ...catalog,
  ].filter((model) => `${model.displayName} ${model.id}`.toLowerCase().includes(query));
  const defaultModel = catalog.find((model) => model.isDefault);
  return (
    <>
      <p className="text-[var(--text-muted)]">
        Default model: {defaultModel?.displayName ?? "Unknown"}
      </p>
      <div className="flex min-w-0 flex-col gap-3">
        <RadioGroup
          label={`${SESSION_PROVIDERS[provider].name} models in menus`}
          value={allModels ? "all" : "chosen"}
          disabled={disabled}
          options={[
            { value: "all", label: "All models, including new ones" },
            { value: "chosen", label: "Only the models I choose" },
          ]}
          onChange={(value) => {
            onChange(value === "all" ? null : selected);
          }}
        />
        {!allModels && (
          <>
            <Button
              className="self-start"
              disabled={disabled || selected.length === 0}
              onClick={() => {
                onChange([]);
              }}
            >
              Deselect all
            </Button>
            {catalog.length > SEARCH_FROM && (
              <TextInput
                type="search"
                label={`Search ${SESSION_PROVIDERS[provider].name} models`}
                placeholder="Search models…"
                value={search}
                onChange={setSearch}
              />
            )}
            <div
              className="flex max-h-60 flex-col gap-1.5 overflow-y-auto"
              role="group"
              aria-label={`${SESSION_PROVIDERS[provider].name} models`}
            >
              {choices.map((model) => (
                <Checkbox
                  key={model.id}
                  label={model.displayName}
                  checked={selected.includes(model.id)}
                  disabled={disabled}
                  onChange={(checked) => {
                    onChange(
                      checked ? [...selected, model.id] : selected.filter((id) => id !== model.id),
                    );
                  }}
                />
              ))}
              {choices.length === 0 && (
                <p className="text-[var(--text-muted)]">No matching models.</p>
              )}
            </div>
            <p className="text-[var(--text-muted)]">The agent’s default stays available.</p>
          </>
        )}
      </div>
    </>
  );
}
