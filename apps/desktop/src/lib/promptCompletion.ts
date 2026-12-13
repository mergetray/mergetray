/** The unfinished reference at a collapsed caret, excluding URLs and email addresses. */
export function completionToken(text: string, start: number, end = start) {
  if (start !== end) return null;
  const prefix = text.slice(0, start);
  const match = /(?:^|\s)([@/$])([^\s]*)$/.exec(prefix);
  const marker = match?.[1];
  const query = match?.[2];
  if (marker === undefined || query === undefined) return null;
  const from = start - query.length - 1;
  if (marker === "/" && text.slice(0, from).trim() !== "") return null;
  return { kind: marker === "@" ? "file" : "command", query, start: from, end: start } as const;
}

/** Preserve text after the caret and leave room for command arguments. */
export function insertCompletion(text: string, start: number, end: number, insertion: string) {
  const suffix = text.slice(end);
  const inserted = insertion + (suffix.startsWith(" ") ? "" : " ");
  return {
    text: text.slice(0, start) + inserted + suffix,
    caret: start + inserted.length + (suffix.startsWith(" ") ? 1 : 0),
  };
}
