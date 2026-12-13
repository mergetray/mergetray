import type { MatchCondition } from "../bindings/MatchCondition";
import type { MatchRule } from "../bindings/MatchRule";
import { conditionsOf } from "../lib/triggerConditions";
import { Button } from "./Button";
import { Field } from "./Field";
import { FieldRow } from "./FieldRow";
import { IconButton } from "./IconButton";
import { CloseIcon, PlusIcon } from "./Icons";
import { Select } from "./Select";
import { TextInput } from "./TextInput";

export function ConditionFields({
  rule,
  onChange,
}: {
  rule: MatchRule | null;
  onChange: (rule: MatchRule | null) => void;
}) {
  const conditions = conditionsOf(rule);
  const change = (all: MatchCondition[]) => {
    onChange(all.length === 0 ? null : { all });
  };
  const replace = (index: number, condition: MatchCondition) => {
    change(conditions.map((other, at) => (at === index ? condition : other)));
  };
  return (
    <fieldset className="flex flex-col gap-3">
      <legend>Conditions</legend>
      <p className="text-[var(--text-muted)]">
        {conditions.length === 0
          ? "Every delivery matches. Add conditions to limit what runs."
          : "All conditions must match. Other deliveries are recorded but run nothing."}
      </p>
      {conditions.map((condition, index) => (
        <div key={index} className="flex flex-col gap-2 rounded border border-[var(--border)] p-3">
          <div className="flex items-center justify-between gap-2">
            <Select
              size="large"
              label={`Condition ${String(index + 1)}`}
              value={condition.kind}
              options={[
                { value: "equals", label: "Value equals" },
                { value: "item_added", label: "Value added to collection" },
              ]}
              onChange={(kind) => {
                replace(
                  index,
                  kind === "item_added"
                    ? {
                        kind,
                        path: condition.path,
                        previousPath: "",
                        value: condition.kind === "equals" ? condition.equals : condition.value,
                      }
                    : {
                        kind: "equals",
                        path: condition.path,
                        equals: condition.kind === "equals" ? condition.equals : condition.value,
                      },
                );
              }}
            />
            <IconButton
              size="large"
              label="Remove condition"
              onClick={() => {
                change(conditions.filter((_, at) => at !== index));
              }}
            >
              <CloseIcon />
            </IconButton>
          </div>
          <FieldRow>
            <Field
              label={condition.kind === "equals" ? "Path" : "Current collection path"}
              required
            >
              <TextInput
                label="Path"
                mono
                value={condition.path}
                onChange={(path) => {
                  replace(index, { ...condition, path });
                }}
              />
            </Field>
            <Field label={condition.kind === "equals" ? "Equals" : "Added value"} required>
              <TextInput
                label="Value"
                value={condition.kind === "equals" ? condition.equals : condition.value}
                onChange={(value) => {
                  replace(
                    index,
                    condition.kind === "equals"
                      ? { ...condition, equals: value }
                      : { ...condition, value },
                  );
                }}
              />
            </Field>
          </FieldRow>
          {condition.kind === "item_added" && (
            <>
              <Field label="Previous collection path" required>
                <TextInput
                  label="Previous collection path"
                  mono
                  value={condition.previousPath}
                  onChange={(previousPath) => {
                    replace(index, { ...condition, previousPath });
                  }}
                />
              </Field>
              <p className="text-[var(--text-muted)]">
                The string must be new. Both paths must contain arrays.
              </p>
            </>
          )}
        </div>
      ))}
      <div>
        <Button
          variant="outline"
          size="standard"
          iconLeft={<PlusIcon />}
          disabled={conditions.length >= 20}
          onClick={() => {
            change([...conditions, { kind: "equals", path: "", equals: "" }]);
          }}
        >
          Add condition
        </Button>
      </div>
    </fieldset>
  );
}
