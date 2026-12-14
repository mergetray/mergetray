const status = document.getElementById("release-status");
const download = document.getElementById("release-download");
const notes = document.getElementById("release-notes");
try {
  const response = await fetch("/updates/latest.json");
  if (!response.ok)
    throw new Error(`Release lookup failed: HTTP ${response.status}`);
  const release = await response.json();
  status.textContent = `Version ${release.version}`;
  notes.textContent = release.notes;
  download.href = release.platforms["darwin-aarch64"].url;
  download.hidden = false;
} catch (error) {
  status.textContent = `The latest build is unavailable. ${error.message}`;
}
