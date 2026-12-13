import type { ComponentProps } from "react";

import type { SessionProvider } from "../bindings/SessionProvider";
import { sessionFailureHelp } from "../lib/sessionFailure";
import { Notice } from "./Notice";

export function SessionFailureNotice({
  provider,
  error,
  ...props
}: Pick<ComponentProps<typeof Notice>, "tone" | "action"> & {
  provider: SessionProvider;
  error: string;
}) {
  const help = sessionFailureHelp(provider, error);
  return (
    <Notice {...props} detail={help ? error : undefined}>
      {help ? (
        <>
          <p className="font-medium">{help.title}</p>
          <p>{help.explanation}</p>
          <p>{help.recovery}</p>
        </>
      ) : (
        <p>{error}</p>
      )}
    </Notice>
  );
}
