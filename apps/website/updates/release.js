const status = document.getElementById("release-status");
const download = document.getElementById("release-download");
const notes = document.getElementById("release-notes");
const formatDate = (iso) => {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  return new Intl.DateTimeFormat("en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  }).format(date);
};
try {
  const response = await fetch("/updates/latest.json");
  if (!response.ok)
    throw new Error(`Release lookup failed: HTTP ${response.status}`);
  const release = await response.json();
  const date = formatDate(release.pub_date);
  status.textContent = `Version ${release.version}${date ? ` · ${date}` : ""}`;
  notes.textContent = release.notes;
  download.href = release.platforms["darwin-aarch64"].url;
  download.hidden = false;
} catch (error) {
  status.textContent = `The latest build is unavailable. ${error.message}`;
}
