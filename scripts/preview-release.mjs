// Versions and describes a preview build for preview-macos.yml.
//
//   node scripts/preview-release.mjs version >> "$GITHUB_OUTPUT"
//   VERSION=… node scripts/preview-release.mjs manifest <signature file> > latest.json
import { readFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { fetchReleaseNotes } from "./update-build.mjs";

const RELEASE_LINE = { major: 0, minor: 3 };
const VERSION_PATTERN = /^(\d+)\.(\d+)\.(\d+)(?:-preview\.(\d+))?$/;

function parseVersion(version, label) {
  const match =
    typeof version === "string" ? VERSION_PATTERN.exec(version) : null;
  if (!match) {
    throw new Error(`Unrecognized ${label}: ${version}`);
  }
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    preview: match[4] === undefined ? null : Number(match[4]),
  };
}

function compareLine(a, b) {
  return a.major - b.major || a.minor - b.minor;
}

// Preview builds carry clean monotonic 0.3.<N> versions so any validated
// preview can be promoted byte-for-byte to Stable without rebuilding.
// Accepts legacy 0.3.<N>-preview.<M> values during the transition.
export function nextPreviewVersion(latestStable, publishedPreview) {
  let floor = 0;
  for (const [value, label] of [
    [latestStable, "published stable version"],
    [publishedPreview, "published preview version"],
  ]) {
    if (value === null) continue;
    const parsed = parseVersion(value, label);
    const lineOrder = compareLine(parsed, RELEASE_LINE);
    if (lineOrder > 0) {
      throw new Error(
        `A newer release line, ${value}, is already published. Update RELEASE_LINE before building.`,
      );
    }
    if (lineOrder === 0) {
      floor = Math.max(floor, parsed.patch);
    }
  }
  return `${RELEASE_LINE.major}.${RELEASE_LINE.minor}.${floor + 1}`;
}

// Rerunning an old workflow run rebuilds its old commit under a new version,
// which could offer people an app that can't open their newer database.
export function assertPublishable({
  run,
  latestCompletedRun = null,
  published = null,
  stableStatus = null,
}) {
  if (!Number.isInteger(run) || run < 1)
    throw new Error("Invalid preview run number.");
  if (
    stableStatus !== null &&
    stableStatus !== "ahead" &&
    stableStatus !== "identical"
  ) {
    throw new Error(
      "This commit is older than the latest stable release. Start a new preview from main.",
    );
  }
  if (
    latestCompletedRun !== null &&
    (!Number.isInteger(latestCompletedRun) || latestCompletedRun < 1)
  ) {
    throw new Error("Invalid latest preview run number.");
  }
  if (latestCompletedRun !== null && latestCompletedRun > run) {
    throw new Error(
      published
        ? `A newer preview, ${published}, is already published. Start a new preview from main.`
        : `A newer preview run (#${latestCompletedRun}) has already completed. Start a new preview from main.`,
    );
  }
  if (published !== null) parseVersion(published, "published preview version");
}

const releaseUrl = (repository) =>
  `https://github.com/${repository}/releases/download/preview`;

async function readGithub(
  repository,
  token,
  path,
  { allowNotFound = false } = {},
) {
  const response = await fetch(
    `https://api.github.com/repos/${repository}/${path}`,
    {
      headers: {
        Authorization: `Bearer ${token}`,
        Accept: "application/vnd.github+json",
      },
    },
  );
  if (allowNotFound && response.status === 404) return null;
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
  const read = (path, options) => readGithub(repository, token, path, options);

  const [latestRelease, previewListing, feed] = await Promise.all([
    read("releases/latest", { allowNotFound: true }),
    read(
      "actions/workflows/preview-macos.yml/runs?branch=main&status=completed&per_page=1",
    ),
    fetch(`${releaseUrl(repository)}/latest.json`),
  ]);

  if (!feed.ok && feed.status !== 404)
    throw new Error(`Preview feed lookup failed: ${feed.status}`);

  const stableTag = latestRelease?.tag_name ?? null;
  const stableVersion =
    typeof stableTag === "string" && stableTag.startsWith("v")
      ? stableTag.slice(1)
      : stableTag;
  const stableStatus = stableTag
    ? (await read(`compare/${stableTag}...${commit}`)).status
    : null;

  const published = feed.ok ? (await feed.json()).version : null;
  const latestCompletedRun =
    previewListing.workflow_runs[0]?.run_number ?? null;

  assertPublishable({
    run,
    latestCompletedRun,
    published,
    stableStatus,
  });
  return nextPreviewVersion(stableVersion, published);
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
    const release = await readGithub(repository, token, "releases/latest", {
      allowNotFound: true,
    });
    const notes = release?.tag_name
      ? await fetchReleaseNotes(repository, token, release.tag_name, commit)
      : null;
    const manifest = previewManifest({
      repository,
      version,
      signature: await readFile(signatureFile, "utf8"),
      notes: notes ?? "- A preview of main.",
      date: new Date().toISOString(),
    });
    console.log(JSON.stringify(manifest, null, 2));
  } else {
    throw new Error(
      "Usage: preview-release.mjs version | manifest <signature file>",
    );
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  await main(process.argv.slice(2));
