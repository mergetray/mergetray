// Selects and verifies a published preview build for promotion to production.
//
//   node scripts/promote-release.mjs select >> "$GITHUB_OUTPUT"
//   node scripts/promote-release.mjs prepare <artifactDir> <outputDir> <notesOutFile>
import { createHash, createPublicKey, verify } from "node:crypto";
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { fetchReleaseNotes } from "./update-build.mjs";

const GITHUB_API_ORIGIN = "https://api.github.com";
const CLEAN_03_VERSION = /^0\.3\.(\d+)$/;
const SEMVER_PATTERN = /^(\d+)\.(\d+)\.(\d+)(?:-preview\.(\d+))?$/;
const ED25519_SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");
const MAX_RUN_PAGES = 5;

function parseSemver(version) {
  const match =
    typeof version === "string" ? SEMVER_PATTERN.exec(version) : null;
  if (!match) {
    throw new Error(`Unrecognized version: ${version}`);
  }
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    preview: match[4] === undefined ? null : Number(match[4]),
  };
}

export function compareSemver(left, right) {
  const a = parseSemver(left);
  const b = parseSemver(right);
  const byCore = a.major - b.major || a.minor - b.minor || a.patch - b.patch;
  if (byCore !== 0) return byCore;
  if (a.preview === b.preview) return 0;
  if (a.preview === null) return 1;
  if (b.preview === null) return -1;
  return a.preview - b.preview;
}

export function normalizeTargetVersion(input) {
  if (input === undefined || input === null) return null;
  const trimmed = String(input).trim();
  if (!trimmed) return null;
  const normalized = trimmed.startsWith("v") ? trimmed.slice(1) : trimmed;
  if (normalized.includes("-preview.")) {
    throw new Error(
      `Preview ${normalized} uses the legacy -preview format and cannot be promoted directly. Run Build macOS preview first.`,
    );
  }
  if (!CLEAN_03_VERSION.test(normalized)) {
    throw new Error(
      `Invalid target version "${trimmed}". Expected a clean 0.3.N preview version.`,
    );
  }
  return normalized;
}

// Verifies a Tauri updater minisign Ed25519 signature (both legacy "Ed" and
// prehashed BLAKE2b-512 "ED" formats) against the base64 public key in
// tauri.updater.conf.json.
export function verifyMinisignSignature(pubkeyBase64, signatureBase64, data) {
  const pubText = Buffer.from(pubkeyBase64.trim(), "base64").toString("utf8");
  const pubLines = pubText.trim().split(/\r?\n/);
  if (pubLines.length < 2) {
    throw new Error("Invalid updater public key format.");
  }
  const pubRaw = Buffer.from(pubLines[1].trim(), "base64");
  if (pubRaw.length !== 42 || pubRaw.subarray(0, 2).toString("ascii") !== "Ed") {
    throw new Error("Unsupported updater public key algorithm or length.");
  }
  const pubKeyId = pubRaw.subarray(2, 10);
  const rawPubKey = pubRaw.subarray(10, 42);
  const publicKey = createPublicKey({
    key: Buffer.concat([ED25519_SPKI_PREFIX, rawPubKey]),
    format: "der",
    type: "spki",
  });

  const sigText = Buffer.from(signatureBase64.trim(), "base64").toString("utf8");
  const sigLines = sigText.trim().split(/\r?\n/);
  if (sigLines.length < 4 || !sigLines[2].startsWith("trusted comment: ")) {
    throw new Error("Invalid updater signature format.");
  }
  const sigRaw = Buffer.from(sigLines[1].trim(), "base64");
  if (sigRaw.length !== 74) {
    throw new Error("Invalid updater signature length.");
  }
  const sigAlg = sigRaw.subarray(0, 2).toString("ascii");
  if (sigAlg !== "Ed" && sigAlg !== "ED") {
    throw new Error(`Unsupported updater signature algorithm: ${sigAlg}`);
  }
  const sigKeyId = sigRaw.subarray(2, 10);
  if (!sigKeyId.equals(pubKeyId)) {
    throw new Error("Updater signature key ID does not match tauri.updater.conf.json.");
  }
  const primarySig = sigRaw.subarray(10, 74);
  const trustedComment = sigLines[2].slice("trusted comment: ".length);
  const globalSig = Buffer.from(sigLines[3].trim(), "base64");
  if (globalSig.length !== 64) {
    throw new Error("Invalid updater global signature length.");
  }

  const payload =
    sigAlg === "ED" ? createHash("blake2b512").update(data).digest() : data;
  if (!verify(null, payload, publicKey, primarySig)) {
    throw new Error("Updater signature verification failed for MergeTray.app.tar.gz.");
  }
  const globalPayload = Buffer.concat([
    primarySig,
    Buffer.from(trustedComment, "utf8"),
  ]);
  if (!verify(null, globalPayload, publicKey, globalSig)) {
    throw new Error("Updater global signature verification failed.");
  }
}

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

async function readGithub(
  repository,
  token,
  path,
  { allowNotFound = false } = {},
) {
  const response = await fetch(`${GITHUB_API_ORIGIN}/repos/${repository}/${path}`, {
    headers: githubHeaders(token),
  });
  if (allowNotFound && response.status === 404) return null;
  if (!response.ok) {
    throw new Error(`GitHub lookup of ${path} failed: ${response.status}`);
  }
  return response.json();
}

async function findPreviewArtifactRun(repository, token, artifactName) {
  const headers = githubHeaders(token);
  let url = `${GITHUB_API_ORIGIN}/repos/${repository}/actions/workflows/preview-macos.yml/runs?branch=main&event=workflow_dispatch&status=success&per_page=30`;
  for (let page = 0; page < MAX_RUN_PAGES && url; page += 1) {
    const response = await fetch(url, { headers });
    if (response.status === 404) return null;
    if (!response.ok) {
      throw new Error(`Preview workflow lookup failed: ${response.status}`);
    }
    const { workflow_runs: runs = [] } = await response.json();
    for (const run of runs) {
      const { artifacts = [] } = await readGithub(
        repository,
        token,
        `actions/runs/${run.id}/artifacts`,
      );
      const match = artifacts.find(
        (artifact) => artifact.name === artifactName && !artifact.expired,
      );
      if (match) return run;
    }
    url = nextPageUrl(response.headers.get("link"));
  }
  return null;
}

export async function selectPreviewForPromotion({
  repository,
  token,
  targetVersion = "",
}) {
  let version = normalizeTargetVersion(targetVersion);
  if (!version) {
    const feed = await fetch(
      `https://github.com/${repository}/releases/download/preview/latest.json`,
    );
    if (feed.status === 404) {
      throw new Error(
        "No published preview was found to promote. Run Build macOS preview first.",
      );
    }
    if (!feed.ok) {
      throw new Error(`Preview feed lookup failed: ${feed.status}`);
    }
    version = normalizeTargetVersion((await feed.json()).version);
    if (!version) {
      throw new Error("Preview feed does not declare a version.");
    }
  }

  const [existingTag, latestStable] = await Promise.all([
    readGithub(repository, token, `releases/tags/v${version}`, {
      allowNotFound: true,
    }),
    readGithub(repository, token, "releases/latest", { allowNotFound: true }),
  ]);

  if (existingTag && !existingTag.draft) {
    throw new Error(`Release v${version} is already published.`);
  }

  const stableTag = latestStable?.tag_name ?? null;
  if (stableTag) {
    const stableVersion = stableTag.startsWith("v")
      ? stableTag.slice(1)
      : stableTag;
    if (compareSemver(version, stableVersion) <= 0) {
      throw new Error(
        `Preview ${version} is not newer than the latest stable release (${stableVersion}).`,
      );
    }
  }

  const artifactName = `MergeTray-preview-${version}`;
  const run = await findPreviewArtifactRun(repository, token, artifactName);
  if (!run) {
    throw new Error(
      `No unexpired preview build artifact (${artifactName}) was found from a successful main preview run.`,
    );
  }

  if (stableTag) {
    const comparison = await readGithub(
      repository,
      token,
      `compare/${stableTag}...${run.head_sha}`,
    );
    if (comparison.status !== "ahead" && comparison.status !== "identical") {
      throw new Error(
        `Preview ${version} (${run.head_sha}) is ${comparison.status} relative to ${stableTag} and cannot be promoted.`,
      );
    }
  }

  return {
    version,
    commit: run.head_sha,
    previewRunId: run.id,
    previewRunNumber: run.run_number,
    artifactName,
    stableTag,
  };
}

export async function preparePromotedUpdate({
  artifactDir,
  outputDir,
  expectedVersion,
  expectedCommit,
  expectedPreviewRunId,
  pubkeyBase64,
  notes = null,
  promotedAt = new Date().toISOString(),
}) {
  const release = JSON.parse(
    await readFile(join(artifactDir, "release.json"), "utf8"),
  );
  if (
    release.version !== expectedVersion ||
    release.commit !== expectedCommit ||
    !/^[a-f0-9]{40}$/.test(release.commit) ||
    release.previewRunId !== expectedPreviewRunId
  ) {
    throw new Error(
      "Preview artifact identity does not match its successful preview workflow run.",
    );
  }

  const archivePath = join(artifactDir, "MergeTray.app.tar.gz");
  const sigPath = join(artifactDir, "MergeTray.app.tar.gz.sig");
  const [archiveBytes, rawSignature] = await Promise.all([
    readFile(archivePath),
    readFile(sigPath, "utf8"),
  ]);
  const signature = rawSignature.trim();
  if (archiveBytes.length === 0) {
    throw new Error("Preview archive MergeTray.app.tar.gz is empty.");
  }
  if (!signature) {
    throw new Error("Preview signature MergeTray.app.tar.gz.sig is empty.");
  }
  verifyMinisignSignature(pubkeyBase64, signature, archiveBytes);

  await mkdir(outputDir, { recursive: true });
  await cp(archivePath, join(outputDir, "MergeTray.app.tar.gz"));
  await cp(sigPath, join(outputDir, "MergeTray.app.tar.gz.sig"));

  const promotedRelease = {
    version: release.version,
    commit: release.commit,
    notes: notes ?? release.notes,
    previewRunId: release.previewRunId,
    previewRunNumber: release.previewRunNumber ?? null,
    promotedAt,
  };
  await writeFile(
    join(outputDir, "release.json"),
    `${JSON.stringify(promotedRelease, null, 2)}\n`,
  );
  return promotedRelease;
}

async function main([command, ...rest]) {
  const {
    GITHUB_REPOSITORY: repository,
    GH_TOKEN: token,
    TARGET_VERSION: targetVersion = "",
    VERSION: version,
    COMMIT: commit,
    PREVIEW_RUN_ID: previewRunId,
    STABLE_TAG: stableTag = "",
  } = process.env;

  if (command === "select") {
    const selected = await selectPreviewForPromotion({
      repository,
      token,
      targetVersion,
    });
    console.log(`version=${selected.version}`);
    console.log(`commit=${selected.commit}`);
    console.log(`preview_run_id=${selected.previewRunId}`);
    console.log(`preview_run_number=${selected.previewRunNumber}`);
    console.log(`artifact_name=${selected.artifactName}`);
    console.log(`stable_tag=${selected.stableTag ?? ""}`);
  } else if (command === "prepare") {
    const [artifactDir, outputDir, notesOutFile] = rest;
    if (!artifactDir || !outputDir || !notesOutFile) {
      throw new Error(
        "Usage: promote-release.mjs prepare <artifactDir> <outputDir> <notesOutFile>",
      );
    }
    const updaterConfig = JSON.parse(
      await readFile(
        new URL(
          "../apps/desktop/src-tauri/tauri.updater.conf.json",
          import.meta.url,
        ),
        "utf8",
      ),
    );
    const pubkeyBase64 = updaterConfig?.plugins?.updater?.pubkey;
    if (typeof pubkeyBase64 !== "string" || !pubkeyBase64.trim()) {
      throw new Error("Could not read updater pubkey from tauri.updater.conf.json.");
    }
    const notes = stableTag
      ? await fetchReleaseNotes(repository, token, stableTag, commit)
      : null;
    const prepared = await preparePromotedUpdate({
      artifactDir,
      outputDir,
      expectedVersion: version,
      expectedCommit: commit,
      expectedPreviewRunId: Number(previewRunId),
      pubkeyBase64,
      notes,
    });
    await writeFile(notesOutFile, `${prepared.notes}\n`);
  } else {
    throw new Error(
      "Usage: promote-release.mjs select | prepare <artifactDir> <outputDir> <notesOutFile>",
    );
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  await main(process.argv.slice(2));
