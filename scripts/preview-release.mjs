// Versions and describes a preview build for preview-macos.yml.
//
//   node scripts/preview-release.mjs version >> "$GITHUB_OUTPUT"
//   VERSION=… node scripts/preview-release.mjs manifest <signature file> > latest.json
import { readFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { fetchReleaseNotes } from "./update-build.mjs";

// Stable versions are 0.3.<build-macos.yml run number>. Counting every run, not
// just published ones, keeps a preview ahead of a stable build of older code
// that is still running.
export function previewVersion(latestStableRun, run) {
  if (!Number.isInteger(latestStableRun))
    throw new Error("Could not find the latest stable build.");
  if (!Number.isInteger(run)) throw new Error("Invalid preview run number.");
  return `0.3.${latestStableRun + 1}-preview.${run}`;
}

// Rerunning an old workflow run rebuilds its old commit under a new version,
// which could offer people an app that can't open their newer database.
export function assertPublishable({ run, published, stableStatus }) {
  if (stableStatus !== "ahead" && stableStatus !== "identical")
    throw new Error(
      "This commit is older than the latest stable build. Start a new preview from main.",
    );
  if (published === null) return;
  const publishedRun = /-preview\.(\d+)$/.exec(published)?.[1];
  if (publishedRun === undefined)
    throw new Error(`Unrecognized published preview version: ${published}`);
  if (Number(publishedRun) > run)
    throw new Error(
      `A newer preview, ${published}, is already published. Start a new preview from main.`,
    );
}

const releaseUrl = (repository) =>
  `https://github.com/${repository}/releases/download/preview`;

export function previewManifest({
  repository,
  version,
  signature,
  notes,
  date,
}) {
  if (!signature.trim()) throw new Error("Update signature is empty.");
  return {
    version,
    notes: `## Version ${version}\n\n${notes}`,
    pub_date: date,
    platforms: {
      "darwin-aarch64": {
        signature: signature.trim(),
        url: `${releaseUrl(repository)}/MergeTray-${version}.app.tar.gz`,
      },
    },
  };
}

async function main([command, signatureFile]) {
  const {
    GITHUB_REPOSITORY: repository,
    GITHUB_SHA: commit,
    GITHUB_RUN_NUMBER: runNumber,
    GH_TOKEN: token,
    VERSION: version,
  } = process.env;
  const read = async (path) => {
    const response = await fetch(
      `https://api.github.com/repos/${repository}/${path}`,
      {
        headers: {
          Authorization: `Bearer ${token}`,
          Accept: "application/vnd.github+json",
        },
      },
    );
    if (!response.ok)
      throw new Error(`GitHub lookup of ${path} failed: ${response.status}`);
    return response.json();
  };

  if (command === "version") {
    const run = Number(runNumber);
    const listing = await read(
      "actions/workflows/build-macos.yml/runs?branch=main&per_page=1",
    );
    const stable = listing.workflow_runs[0];
    const next = previewVersion(stable?.run_number, run);
    const comparison = await read(`compare/${stable.head_sha}...${commit}`);
    const feed = await fetch(`${releaseUrl(repository)}/latest.json`);
    if (!feed.ok && feed.status !== 404)
      throw new Error(`Preview feed lookup failed: ${feed.status}`);
    assertPublishable({
      run,
      published: feed.ok ? (await feed.json()).version : null,
      stableStatus: comparison.status,
    });
    console.log(`version=${next}`);
  } else if (command === "manifest" && signatureFile && version) {
    const release = await read("releases/latest");
    const notes = await fetchReleaseNotes(
      repository,
      token,
      release.tag_name,
      commit,
    );
    const manifest = previewManifest({
      repository,
      version,
      signature: await readFile(signatureFile, "utf8"),
      notes: notes ?? "- A preview of main.",
      date: new Date().toISOString(),
    });
    console.log(JSON.stringify(manifest, null, 2));
  } else {
    throw new Error("Usage: preview-release.mjs version | manifest <signature file>");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  await main(process.argv.slice(2));
