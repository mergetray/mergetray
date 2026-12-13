/** The update feed keeps newest-first Markdown sections for each published version. */
export function updateNotesSince(notes: string, currentVersion: string | null): string {
  return notes
    .split(/(?=^## Version )/m)
    .filter((section) => {
      const version = /^## Version (\S+)/.exec(section)?.[1];
      return (
        !version ||
        !currentVersion ||
        version.localeCompare(currentVersion, "en", { numeric: true }) > 0
      );
    })
    .join("")
    .trim();
}
