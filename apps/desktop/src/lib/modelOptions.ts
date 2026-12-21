import type { ModelSelection } from "../bindings/ModelSelection";
import type { HiddenModel } from "../bindings/HiddenModel";
import type { ModelOption } from "../bindings/ModelOption";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { SelectOption } from "../components/Select";

const EFFORT_LABELS: Record<string, string> = {
  off: "Off",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "Extra high",
  max: "Max",
};

/** Plain sentence-case label for a reasoning effort level. */
export function effortLabel(effort: string): string {
  const known = EFFORT_LABELS[effort.toLowerCase()];
  if (known !== undefined) return known;
  return effort === "" ? effort : effort.charAt(0).toUpperCase() + effort.slice(1);
}

/** A model id without its context variant: `claude-opus-5-5[1m]` → `claude-opus-5-5`. */
function baseModel(id: string): string {
  return id.split("[")[0]?.trim() ?? id;
}

/**
 * The choice that stands for a model id: the one with that id, or the alias
 * that means it today. Sessions record the full id ("claude-opus-5-5") even
 * when they started from an alias ("opus").
 */
export function findModel(
  models: readonly ModelOption[],
  id: string | null,
): ModelOption | undefined {
  if (id === null) return undefined;
  return (
    models.find((model) => model.id === id) ??
    models.find(
      (model) => model.resolvedId !== null && baseModel(model.resolvedId) === baseModel(id),
    )
  );
}

/** A model id's context variant: `claude-opus-5-5[1m]` → `1m`. */
function variant(id: string): string | null {
  return /\[([^\]]+)\]/.exec(id)?.[1] ?? null;
}

/**
 * How `id` differs from what `model` means, such as "1M" for 1M context, or
 * "standard" when the choice means a variant `id` lacks. `null` if they match.
 */
function variantNote(model: ModelOption, id: string): string | null {
  const own = variant(id);
  if (own === variant(model.resolvedId ?? model.id)) return null;
  return own === null ? "standard" : own.toUpperCase();
}

/**
 * A name for a Claude model the list doesn't have: `claude-opus-5-6` → "Opus 5.6".
 * `undefined` for anything else, so an unfamiliar id is shown as it is.
 */
function claudeModelName(id: string): string | undefined {
  const [, family, version] =
    /^claude-([a-z]+)-(\d{1,3}(?:-\d{1,3})*)(?:-\d{8})?$/.exec(baseModel(id)) ?? [];
  if (family === undefined || version === undefined) return undefined;
  const name = `${family.charAt(0).toUpperCase()}${family.slice(1)} ${version.replaceAll("-", ".")}`;
  const context = variant(id);
  return context === null ? name : `${name} (${context.toUpperCase()})`;
}

/** A readable name for a model id, or `undefined` if there isn't one. */
export function modelLabel(models: readonly ModelOption[], id: string | null): string | undefined {
  if (id === null) return undefined;
  const model = findModel(models, id);
  if (model === undefined) return claudeModelName(id);
  const note = variantNote(model, id);
  return note === null ? model.displayName : `${model.displayName} (${note})`;
}

/** Filter menu choices without changing the configured model. */
export function modelOptions(
  models: readonly ModelOption[],
  hidden: readonly HiddenModel[],
  provider: SessionProvider,
  current: string | null,
  allowDefault: boolean,
  selections: readonly ModelSelection[] = [],
): SelectOption[] {
  const selection = selections.find((entry) => entry.provider === provider);
  const isHidden = (id: string) =>
    selection
      ? !selection.models.includes(id)
      : hidden.some((entry) => entry.provider === provider && entry.model === id);
  const visible = models.filter((model) => !isHidden(model.id));
  const defaultName = visible.find((model) => model.isDefault)?.displayName;
  const matched = findModel(models, current);
  // The choice that is the current model exactly; a variant it lacks is a choice of its own.
  const same =
    matched !== undefined && current !== null && variantNote(matched, current) === null
      ? matched
      : undefined;
  const ownEntry =
    current !== null &&
    same === undefined &&
    // Settings hide and shortlist aliases, so the choice it belongs to decides.
    !isHidden(matched?.id ?? current);
  return [
    ...(allowDefault
      ? [{ value: "", label: `Default${defaultName ? ` (${defaultName})` : ""}` }]
      : []),
    ...(ownEntry ? [{ value: current, label: modelLabel(models, current) ?? current }] : []),
    // The current model keeps its own id, so leaving the menu alone changes nothing.
    ...visible.map((model) => ({
      value: model === same && current !== null ? current : model.id,
      label: model.displayName,
    })),
  ];
}
