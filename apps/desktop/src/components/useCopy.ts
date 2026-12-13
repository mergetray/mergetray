import { useEffect, useState } from "react";
import { apiErrorOf } from "../api";
import type { ApiError } from "../bindings/ApiError";

/** How long "Copied" shows before the button can be read as "Copy" again. */
const COPIED_MS = 2000;

/** Copies `text` to the clipboard, with a brief "copied" state and the error if it fails. */
export function useCopy(text: string | (() => string)) {
  const [copying, setCopying] = useState(false);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => {
      setCopied(false);
    }, COPIED_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [copied]);
  const copy = async () => {
    setCopying(true);
    setError(null);
    try {
      await navigator.clipboard.writeText(typeof text === "string" ? text : text());
      setCopied(true);
    } catch (caught) {
      setCopied(false);
      setError(apiErrorOf(caught));
    } finally {
      setCopying(false);
    }
  };
  return { copy, copied, copying, error };
}
