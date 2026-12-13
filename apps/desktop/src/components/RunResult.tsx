import { Disclosure } from "./Disclosure";
import { Prose } from "./Prose";

/** The saved answer, opened while a run needs review. */
export function RunResult({ text, needsAttention }: { text: string; needsAttention: boolean }) {
  return (
    <Disclosure title="Result" defaultOpen={needsAttention}>
      <Prose text={text} />
    </Disclosure>
  );
}
