const GITHUB_API_ORIGIN = "https://api.github.com";
const PROMOTED_ARTIFACT = /^MergeTray-update-(0\.3\.\d+)-([a-f0-9]{40})$/;

function githubHeaders(token) {
  return {
    Authorization: `Bearer ${token}`,
    Accept: "application/vnd.github+json",
  };
}

function nextPageUrl(linkHeader) {
  if (!linkHeader) return null;
  const match = linkHeader.match(/<([^>]+)>;\s*rel="next"/);
  if (!match) return null;
  const nextUrl = new URL(match[1]);
  if (nextUrl.origin !== GITHUB_API_ORIGIN) {
    throw new Error(`Unexpected pagination URL: ${nextUrl.origin}`);
  }
  return nextUrl.toString();
}

// GitHub is the source of release eligibility. Prefers the newest successful
// promoted release (`promote-release.yml`), and falls back to the latest
// historical `build-macos.yml` run until the first promotion completes.
export async function findUpdateBuild(
  repository,
  token,
  publish,
  { requireBuild = false } = {},
) {
  const base = `${GITHUB_API_ORIGIN}/repos/${repository}/actions`;
  const headers = githubHeaders(token);
  async function read(url, { allowNotFound = false } = {}) {
    const response = await fetch(url, { headers });
    if (allowNotFound && response.status === 404) return null;
    if (!response.ok)
      throw new Error(`Build lookup failed: ${response.status}`);
    return response.json();
  }

  const promotedListing = await read(
    `${base}/workflows/promote-release.yml/runs?branch=main&event=workflow_dispatch&status=success&per_page=1`,
    { allowNotFound: true },
  );
  const promotedRun = promotedListing?.workflow_runs?.[0] ?? null;
  if (promotedRun) {
    const { artifacts } = await read(`${base}/runs/${promotedRun.id}/artifacts`);
    const match = artifacts
      .map((artifact) => {
        const parsed = PROMOTED_ARTIFACT.exec(artifact.name);
        return parsed
          ? { artifact, version: parsed[1], commit: parsed[2] }
          : null;
      })
      .find(Boolean);
    if (!match || (publish && match.artifact.expired)) {
      throw new Error(
        "The latest promoted release has no signed update package. Keeping the deployed site unchanged.",
      );
    }
    return {
      run: promotedRun,
      artifactName: publish ? match.artifact.name : null,
      version: match.version,
      commit: match.commit,
    };
  }

  // Transition fallback before the first promote-release.yml run succeeds.
  const legacyListing = await read(
    `${base}/workflows/build-macos.yml/runs?branch=main&event=workflow_dispatch&status=success&per_page=1`,
    { allowNotFound: true },
  );
  const legacyRun = legacyListing?.workflow_runs?.[0] ?? null;
  if (!legacyRun) {
    if (publish && requireBuild)
      throw new Error("No promoted release is available to publish.");
    return null;
  }
  const version = `0.3.${legacyRun.run_number}`;
  const commit = legacyRun.head_sha;
  if (!publish) return { run: legacyRun, artifactName: null, version, commit };
  const { artifacts } = await read(`${base}/runs/${legacyRun.id}/artifacts`);
  const artifactName = `MergeTray-update-${commit}`;
  if (
    !artifacts.some(
      (artifact) => artifact.name === artifactName && !artifact.expired,
    )
  ) {
    throw new Error(
      "The latest successful build has no signed update package. Keeping the deployed site unchanged.",
    );
  }
  return { run: legacyRun, artifactName, version, commit };
}

// Collect single-parent commit subjects between two commits in this repository.
// Returns null when the base commit is unknown in this repository (HTTP 404),
// such as the first release published from a fresh public repository.
export async function fetchReleaseNotes(repository, token, base, head) {
  const headers = githubHeaders(token);
  const lines = [];
  let url = `${GITHUB_API_ORIGIN}/repos/${repository}/compare/${base}...${head}?per_page=100`;
  while (url) {
    const response = await fetch(url, { headers });
    if (response.status === 404) return null;
    if (!response.ok)
      throw new Error(`Compare lookup failed: ${response.status}`);
    const page = await response.json();
    for (const commit of page.commits ?? []) {
      if (Array.isArray(commit.parents) && commit.parents.length === 1) {
        const subject = (commit.commit?.message ?? "").split(/\r?\n/, 1)[0];
        lines.push(`- ${subject}`);
      }
    }
    url = nextPageUrl(response.headers.get("link"));
  }
  return lines.join("\n").trim() || "- Rebuilt without code changes.";
}

// Collect publication timestamps for published GitHub Releases (`vX.Y.Z`).
// Returns an empty map when the repository has no releases endpoint (HTTP 404).
export async function fetchReleaseDates(repository, token) {
  const headers = githubHeaders(token);
  const dates = new Map();
  let url = `${GITHUB_API_ORIGIN}/repos/${repository}/releases?per_page=100`;
  while (url) {
    const response = await fetch(url, { headers });
    if (response.status === 404) return dates;
    if (!response.ok)
      throw new Error(`Release lookup failed: ${response.status}`);
    const page = await response.json();
    for (const release of page) {
      if (release.draft || release.prerelease || !release.published_at)
        continue;
      const version =
        typeof release.tag_name === "string" && release.tag_name.startsWith("v")
          ? release.tag_name.slice(1)
          : null;
      if (version && !dates.has(version)) {
        dates.set(version, release.published_at);
      }
    }
    url = nextPageUrl(response.headers.get("link"));
  }
  return dates;
}
