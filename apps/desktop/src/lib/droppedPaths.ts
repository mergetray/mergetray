/**
 * The characters Ghostty backslash-escapes when it pastes a dropped file's
 * path. Matching it means programs that read dropped paths (Claude Code turns
 * an image path into an attached image) see what they see in Ghostty.
 */
const SHELL_SPECIAL = /[\\ ()[\]{}<>"'`!#$&;|*?\t]/g;

export function shellEscapePath(path: string): string {
  return path
    .replace(SHELL_SPECIAL, "\\$&")
    .replace(/[\r\n]/g, (character) => (character === "\n" ? "$'\\n'" : "$'\\r'"));
}

/** Dropped paths as a terminal paste: escaped, space-separated, with a trailing space. */
export function droppedPathsText(paths: readonly string[]): string {
  return `${paths.map(shellEscapePath).join(" ")} `;
}
