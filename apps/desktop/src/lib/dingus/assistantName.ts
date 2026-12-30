/**
 * What the assistant is called: the name of the skin in use, or Dingus in the
 * built-in wizard. The interface takes it from `useAssistantName`, never a literal.
 */

export const DEFAULT_ASSISTANT_NAME = "Dingus";
/** The longest name a skin can have, so it fits a placeholder or a tab. Matches the core. */
export const MAX_ASSISTANT_NAME_CHARS = 24;

/** The assistant's name with `skin` in use (null for the wizard). */
export function assistantNameOf(skin: { name: string } | null): string {
  if (skin === null) return DEFAULT_ASSISTANT_NAME;
  // Names saved before the limit could be longer, or span lines.
  const name = skin.name.replace(/\s+/gu, " ").trim();
  if (name === "") return DEFAULT_ASSISTANT_NAME;
  const chars = Array.from(name);
  return chars.length <= MAX_ASSISTANT_NAME_CHARS
    ? name
    : `${chars
        .slice(0, MAX_ASSISTANT_NAME_CHARS - 1)
        .join("")
        .trimEnd()}…`;
}
