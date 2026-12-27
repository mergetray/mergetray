// Versions and describes a preview build for preview-macos.yml.
//
//   node scripts/preview-release.mjs version >> "$GITHUB_OUTPUT"
//   VERSION=… node scripts/preview-release.mjs manifest <signature file> > latest.json
import { readFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { fetchReleaseNotes } from "./update-build.mjs";

const PREVIEW_VERSION = /^(\d+)\.(\d+)\.(\d+)-preview\.(\d+)$/;

function parsePreviewVersion(version) {
  const match =
    typeof version === "string" ? PREVIEW_VERSION.exec(version) : null;
  if (!match)
    throw new Error(`Unrecognized published preview version: ${version}`);
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    preview: Number(match[4]),
  };
}

function compareRelease(a, b) {
  return a.major - b.major || a.minor - b.minor || a.patch - b.patch;
}

// Stable versions are 0.3.<build-macos.yml run number>. Counting every run, not
// just published ones, keeps a preview ahead of a stable build of older code
// that is still running. Preview numbers start at 1 for each target release.
export function previewVersion(latestStableRun, published) {
  if (!Number.isInteger(latestStableRun) || latestStableRun < 0)
    throw new Error("Could not find the latest stable build.");
  const target = { major: 0, minor: 3, patch: latestStableRun + 1 };
  let number = 1;
  if (published !== null) {
    const current = parsePreviewVersion(published);
    const ordering = compareRelease(current, target);
    if (ordering > 0)
      throw new Error(
        `A newer preview, ${published}, is already published. Start a new preview from main.`,
      );
    if (ordering === 0) number = current.preview + 1;
  }
  return `${target.major}.${target.minor}.${target.patch}-preview.${number}`;
}

// Rerunning an old workflow run rebuilds its old commit under a new version,
// which could offer people an app that can't open their newer database.
export function assertPublishable({
  run,
  latestCompletedRun = null,
  published = null,
  stableStatus,
}) {
  if (!Number.isInteger(run) || run < 1)
    throw new Error("Invalid preview run number.");
  if (stableStatus !== "ahead" && stableStatus !== "identical")
    throw new Error(
      "This commit is older than the latest stable build. Start a new preview from main.",
    );
  if (
    latestCompletedRun !== null &&
    (!Number.isInteger(latestCompletedRun) || latestCompletedRun < 1)
  )
    throw new Error("Invalid latest preview run number.");
  if (latestCompletedRun !== null && latestCompletedRun > run)
    throw new Error(
      published
        ? `A newer preview, ${published}, is already published. Start a new preview from main.`
        : `A newer preview run (#${latestCompletedRun}) has already completed. Start a new preview from main.`,
    );
  if (published !== null) parsePreviewVersion(published);
}

const releaseUrl = (repository) =>
  `https://github.com/${repository}/releases/download/preview`;

async function readGithub(repository, token, path) {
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
}

export async function resolvePreviewVersion({
  repository,
  commit,
  runNumber,
  token,
}) {
  const run = Number(runNumber);
  if (!Number.isInteger(run) || run < 1)
    throw new Error("Invalid preview run number.");
  const read = (path) => readGithub(repository, token, path);
  const listing = await read(
    "actions/workflows/build-macos.yml/runs?branch=main&per_page=1",
  );
  const stable = listing.workflow_runs[0];
  if (!Number.isInteger(stable?.run_number) || stable.run_number < 0)
    throw new Error("Could not find the latest stable build.");
  const [comparison, previewListing, feed] = await Promise.all([
    read(`compare/${stable.head_sha}...${commit}`),
    read(
      "actions/workflows/preview-macos.yml/runs?branch=main&status=completed&per_page=1",
    ),
    fetch(`${releaseUrl(repository)}/latest.json`),
  ]);
  if (!feed.ok && feed.status !== 404)
    throw new Error(`Preview feed lookup failed: ${feed.status}`);
  const published = feed.ok ? (await feed.json()).version : null;
  const latestCompletedRun =
    previewListing.workflow_runs[0]?.run_number ?? null;
  assertPublishable({
    run,
    latestCompletedRun,
    published,
    stableStatus: comparison.status,
  });
  return previewVersion(stable.run_number, published);
}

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

  if (command === "version") {
    const next = await resolvePreviewVersion({
      repository,
      commit,
      runNumber,
      token,
    });
    console.log(`version=${next}`);
  } else if (command === "manifest" && signatureFile && version) {
    const release = await readGithub(repository, token, "releases/latest");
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
