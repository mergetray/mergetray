import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { CheckIcon, CopyIcon } from "./Icons";
import { useCopy } from "./useCopy";

/** A compact icon button that copies `text`, named "Copy <what>". Pass a function to build the text only on click. */
export function CopyButton({ text, what }: { text: string | (() => string); what: string }) {
  const { copy, copied, copying, error } = useCopy(text);
  const title = copied ? "Copied" : `Copy ${what}`;
  return (
    <>
      <IconButton
        size="compact"
        variant="ghost"
        loading={copying}
        label={title}
        title={title}
        onClick={() => {
          void copy();
        }}
      >
        {copied ? <CheckIcon /> : <CopyIcon />}
      </IconButton>
      {error && <ErrorNotice error={error} />}
    </>
  );
}
