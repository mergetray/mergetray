/** `0.3.10-preview.4` comes before `0.3.10`, and after `0.3.9`. */
function compareVersions(left: string, right: string): number {
  const [leftRelease = "", leftPreview] = left.split("-", 2);
  const [rightRelease = "", rightPreview] = right.split("-", 2);
  const byRelease = leftRelease.localeCompare(rightRelease, "en", { numeric: true });
  if (byRelease !== 0) return byRelease;
  if (leftPreview === undefined || rightPreview === undefined)
    return Number(leftPreview === undefined) - Number(rightPreview === undefined);
  return leftPreview.localeCompare(rightPreview, "en", { numeric: true });
}

/** The update feed keeps newest-first Markdown sections for each published version. */
export function updateNotesSince(notes: string, currentVersion: string | null): string {
  return notes
    .split(/(?=^## Version )/m)
    .filter((section) => {
      const version = /^## Version (\S+)/.exec(section)?.[1];
      return !version || !currentVersion || compareVersions(version, currentVersion) > 0;
    })
    .join("")
    .trim();
}
