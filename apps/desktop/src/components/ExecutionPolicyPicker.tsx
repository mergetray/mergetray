import { useObservationTools, useStreamDeviceContext } from "../api/queries";
import { apiErrorOf } from "../api";
import type { ExecutionPolicy } from "../bindings/ExecutionPolicy";
import { Checkbox } from "./Checkbox";
import { Disclosure } from "./Disclosure";
import { ErrorNotice } from "./ErrorNotice";

export function ExecutionPolicyPicker({
  value,
  onChange,
}: {
  value: ExecutionPolicy;
  onChange: (policy: ExecutionPolicy) => void;
}) {
  const deviceId = useStreamDeviceContext();
  const observation = value.kind === "observation";
  const catalog = useObservationTools(observation, deviceId);
  return (
    <fieldset className="flex flex-col gap-2">
      <legend>Permissions</legend>
      <Checkbox
        label="Observation only (Codex)"
        checked={observation}
        onChange={(checked) => {
          onChange(checked ? { kind: "observation", tools: [] } : { kind: "ordinary" });
        }}
      />
      {value.kind === "observation" && (
        <>
          <p className="text-[var(--text-muted)]">
            Read-only files, no shell, browser or MergeTray writes. Trust selected HTTP servers to
            honor their read-only metadata; sign-in is checked when a tool runs.
          </p>
          {value.tools.map((tool) => (
            <Checkbox
              key={`${tool.server}/${tool.name}`}
              label={`${tool.server}/${tool.name} (saved selection)`}
              checked
              onChange={() => {
                onChange({
                  kind: "observation",
                  tools: value.tools.filter(
                    (t) => t.server !== tool.server || t.name !== tool.name,
                  ),
                });
              }}
            />
          ))}
          {catalog.data
            ?.filter(
              (tool) => !value.tools.some((t) => t.server === tool.server && t.name === tool.name),
            )
            .map((tool) => (
              <div key={`${tool.server}/${tool.name}`}>
                <Checkbox
                  label={`${tool.server}/${tool.name} · ${tool.httpOrigin}`}
                  checked={false}
                  onChange={() => {
                    onChange({ kind: "observation", tools: [...value.tools, tool] });
                  }}
                />
                <Disclosure title="Read tool contract">
                  <pre className="whitespace-pre-wrap break-all">
                    {JSON.stringify(tool.descriptor, null, 2)}
                  </pre>
                </Disclosure>
              </div>
            ))}
          {catalog.isPending && <p>Loading supported read tools…</p>}
          {catalog.isError && <ErrorNotice error={apiErrorOf(catalog.error)} />}
          {catalog.data?.length === 0 && <p>No supported HTTP read tools were discovered.</p>}
        </>
      )}
    </fieldset>
  );
}
