import { test } from "node:test";
import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";

const workflowsDir = new URL("../.github/workflows/", import.meta.url);
const pinnedUses = /^[^@\s]+@[0-9a-f]{40}$/;

test("all GitHub Actions in .github/workflows are pinned to full 40-character commit SHAs", async () => {
  const entries = (
    await readdir(new URL("../", workflowsDir), { recursive: true })
  ).filter(
    (name) =>
      /^(workflows|actions)\//.test(name) &&
      (name.endsWith(".yml") || name.endsWith(".yaml")),
  );
  assert.ok(entries.length > 0, "Expected at least one workflow file");

  const unpinned = [];
  for (const name of entries.sort()) {
    const content = await readFile(
      new URL(name, new URL("../", workflowsDir)),
      "utf8",
    );
    const lines = content.split(/\r?\n/);
    for (let index = 0; index < lines.length; index += 1) {
      const match = lines[index].match(/^\s*(?:-\s*)?uses:\s*([^\s#]+)/);
      if (!match) continue;
      const target = match[1].replace(/^['"]|['"]$/g, "");
      if (target.startsWith("./")) continue;
      if (!pinnedUses.test(target)) {
        unpinned.push(`${name}:${index + 1}: ${target}`);
      }
    }
  }

  assert.deepEqual(
    unpinned,
    [],
    `Unpinned GitHub Actions found:\n${unpinned.join("\n")}`,
  );
});

test("production releases require promoting a preview (no independent build-macos.yml) and verify artifacts on Linux", async () => {
  await assert.rejects(
    readFile(new URL("build-macos.yml", workflowsDir), "utf8"),
    { code: "ENOENT" },
    "Expected build-macos.yml to be removed so production builds cannot bypass previews",
  );
  const content = await readFile(
    new URL("promote-release.yml", workflowsDir),
    "utf8",
  );
  assert.match(
    content,
    /^name: Promote preview to production$/m,
    "Expected promote-release.yml to be named Promote preview to production",
  );
  assert.match(
    content,
    /\n  promote:\n    if: github\.repository == 'mergetray\/mergetray' && github\.ref == 'refs\/heads\/main'\n/,
    "Expected promote-release.yml promote job to guard promotion to mergetray/mergetray refs/heads/main",
  );
  assert.match(
    content,
    /\n    runs-on: ubuntu-26\.04\n/,
    "Expected promote-release.yml to promote the already-signed preview artifact on Linux without rebuilding",
  );
  assert.doesNotMatch(
    content,
    /build-macos-app|TAURI_SIGNING_PRIVATE_KEY|APPLE_CERTIFICATE/,
    "Expected promote-release.yml never to rebuild or re-sign binaries",
  );
  assert.match(
    content,
    /name: MergeTray-update-\$\{\{ steps\.select\.outputs\.version \}\}-\$\{\{ steps\.select\.outputs\.commit \}\}/,
    "Expected promote-release.yml to encode both promoted version and commit in its update artifact name",
  );
  assert.match(
    content,
    /node scripts\/promote-release\.mjs select/,
    "Expected promote-release.yml to select a verified preview build",
  );
  assert.match(
    content,
    /node scripts\/promote-release\.mjs prepare/,
    "Expected promote-release.yml to verify the preview artifact signature and metadata before publishing",
  );
  assert.equal(
    content.match(/secrets\.RELEASE_TOKEN \|\| github\.token/g)?.length,
    1,
    "Expected promote-release.yml to scope optional RELEASE_TOKEN strictly to the Publish GitHub Release step",
  );
  const publishSection = content.slice(
    content.indexOf("- name: Publish GitHub Release"),
  );
  assert.match(
    publishSection,
    /GH_TOKEN: \$\{\{ secrets\.RELEASE_TOKEN \|\| github\.token \}\}/,
    "Expected Publish GitHub Release to use optional RELEASE_TOKEN with github.token fallback",
  );
  assert.match(
    publishSection,
    /--target "\$COMMIT"/,
    "Expected Publish GitHub Release to keep targeting the preview build commit",
  );
});

test("preview-macos.yml is manual, builds main only on macOS, uploads a promotable preview artifact, and stays off the stable feed", async () => {
  const content = await readFile(
    new URL("preview-macos.yml", workflowsDir),
    "utf8",
  );
  assert.match(content, /\non:\n  workflow_dispatch:\n\npermissions:/);
  assert.match(
    content,
    /\n    if: github\.repository == 'mergetray\/mergetray' && github\.ref == 'refs\/heads\/main'\n/,
  );
  assert.match(
    content,
    /\n    runs-on: blacksmith-6vcpu-macos-26\n/,
    "Expected preview-macos.yml to build on blacksmith-6vcpu-macos-26",
  );
  assert.match(content, /--prerelease --latest=false/);
  assert.match(
    content,
    /name: MergeTray-preview-\$\{\{ steps\.version\.outputs\.version \}\}/,
    "Expected preview-macos.yml to upload a promotable preview artifact named after its version",
  );
  // The website publishes only from promote-release.yml's MergeTray-update-* artifact.
  assert.doesNotMatch(content, /MergeTray-update-/);
  const website = await readFile(new URL("website.yml", workflowsDir), "utf8");
  assert.match(website, /workflows: \[Promote preview to production\]/);
  assert.doesNotMatch(content, /^name: Promote preview to production$/m);
});

test("website.yml guards Pages deployment and update publication to mergetray/mergetray", async () => {
  const content = await readFile(new URL("website.yml", workflowsDir), "utf8");
  assert.match(
    content,
    /\n  deploy:\n    if: github\.repository == 'mergetray\/mergetray' && github\.event_name != 'pull_request'\n/,
    "Expected website.yml deploy job to guard GitHub Pages deployment to mergetray/mergetray",
  );
  assert.match(
    content,
    /PUBLISH_UPDATES: \$\{\{ github\.repository == 'mergetray\/mergetray' && github\.event_name != 'pull_request' \}\}/,
    "Expected website.yml to guard PUBLISH_UPDATES to mergetray/mergetray",
  );
  assert.match(
    content,
    /REQUIRE_UPDATE_BUILD: \$\{\{ github\.repository == 'mergetray\/mergetray' && github\.event_name == 'workflow_run' \}\}/,
    "Expected website.yml to guard REQUIRE_UPDATE_BUILD to mergetray/mergetray",
  );
});

test("website.yml deploys on main pushes for website, docs, and website build/publish changes", async () => {
  const content = await readFile(new URL("website.yml", workflowsDir), "utf8");
  const triggers = content.slice(
    content.indexOf("\non:"),
    content.indexOf("\npermissions:"),
  );
  const prStart = triggers.indexOf("\n  pull_request:\n");
  const pushStart = triggers.indexOf("\n  push:\n");
  const workflowRunStart = triggers.indexOf("\n  workflow_run:\n");
  assert.notEqual(prStart, -1, "Expected website.yml to have a pull_request trigger");
  assert.notEqual(pushStart, -1, "Expected website.yml to have a push trigger");
  assert.notEqual(
    workflowRunStart,
    -1,
    "Expected website.yml to have a workflow_run trigger",
  );

  const prBlock = triggers.slice(prStart, pushStart);
  const pushBlock = triggers.slice(pushStart, workflowRunStart);

  assert.match(
    pushBlock,
    /\n    branches: \[main\]\n/,
    "Expected website.yml push trigger to target main only",
  );

  const parsePaths = (block) =>
    [...block.matchAll(/^\s{6}-\s+([^\s#]+)/gm)].map((match) => match[1]);
  const prPaths = parsePaths(prBlock);
  const pushPaths = parsePaths(pushBlock);

  for (const path of [
    "apps/docs/**",
    "apps/website/**",
    "apps/desktop/src/lib/explodedModule/**",
    "apps/desktop/vite.website.config.ts",
    "apps/desktop/vite.config.ts",
    "scripts/build-website.mjs",
    "scripts/publish-update.mjs",
    "scripts/update-build.mjs",
    "package.json",
    "pnpm-lock.yaml",
    ".github/workflows/website.yml",
  ]) {
    assert.ok(
      pushPaths.includes(path),
      `Expected website.yml push.paths to include ${path}`,
    );
    assert.ok(
      prPaths.includes(path),
      `Expected website.yml pull_request.paths to include ${path}`,
    );
  }
  assert.deepEqual(
    pushPaths.filter((path) => path.endsWith(".test.mjs")),
    [],
    "Expected website.yml push.paths not to deploy on test-only script edits",
  );
});

test("release-drafter.yml guards draft release creation to mergetray/mergetray", async () => {
  const content = await readFile(
    new URL("release-drafter.yml", workflowsDir),
    "utf8",
  );
  assert.match(
    content,
    /\n  draft:\n    if: github\.repository == 'mergetray\/mergetray'\n/,
    "Expected release-drafter.yml draft job to guard execution to mergetray/mergetray",
  );
});

test("ci.yml supports merge_group, guards Blacksmith runners to non-fork mergetray runs, and keeps the required `check` status", async () => {
  const content = await readFile(new URL("ci.yml", workflowsDir), "utf8");
  const { LANES } = await import("./ci-changes.mjs");

  // A top-level paths filter would leave skipped PRs waiting for `check` forever.
  const triggers = content.slice(content.indexOf("\non:"), content.indexOf("\npermissions:"));
  assert.doesNotMatch(triggers, /paths(-ignore)?:/);
  assert.match(triggers, /\n  pull_request:\n/);
  assert.match(triggers, /\n  merge_group:\n/);
  assert.doesNotMatch(
    triggers,
    /\n  push:\n/,
    "Expected ci.yml not to duplicate merge_group checks on push to main",
  );

  assert.match(content, /\n  changes:\n    runs-on: ubuntu-/);
  assert.doesNotMatch(
    content,
    /\n  rustfmt:\n/,
    "Expected rust-desktop to run without a separate serial rustfmt gate job",
  );

  const blacksmithMacos =
    "${{ github.repository == 'mergetray/mergetray' && (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == 'mergetray/mergetray') && 'blacksmith-6vcpu-macos-26' || 'macos-15' }}";
  const blacksmithLinux =
    "${{ github.repository == 'mergetray/mergetray' && (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == 'mergetray/mergetray') && 'blacksmith-8vcpu-ubuntu-2404' || 'ubuntu-26.04' }}";

  for (const lane of LANES) {
    assert.match(
      content,
      new RegExp(
        `\\n  ${lane}:\\n    needs: changes\\n    if: needs\\.changes\\.outputs\\.${lane} == 'true'\\n`,
      ),
      `Expected a ${lane} job gated on changes`,
    );
    assert.match(
      content,
      new RegExp(`\\./scripts/check\\.sh --lane ${lane}\\n`),
      `Expected the ${lane} job to run ./scripts/check.sh --lane ${lane}`,
    );
    const job = content.slice(content.indexOf(`\n  ${lane}:\n`));
    const runner = job.match(/\n    runs-on: ([^\n]+)/)?.[1];
    const expected =
      lane === "rust-desktop"
        ? runner === blacksmithMacos
        : lane === "rust-core" || lane === "desktop"
          ? runner === blacksmithLinux
          : runner?.startsWith("ubuntu-");
    assert.ok(expected, `Unexpected runner for ${lane}: ${runner}`);
  }

  assert.match(
    content,
    new RegExp(
      `\\n  check:\\n    if: always\\(\\)\\n    needs: \\[changes, ${LANES.join(", ")}\\]\\n    runs-on: ubuntu-`,
    ),
    "Expected a `check` gate job that always runs after every lane",
  );
});

test("codeql.yml runs post-merge and on a schedule without blocking pull requests or merge groups", async () => {
  const content = await readFile(new URL("codeql.yml", workflowsDir), "utf8");
  const triggers = content.slice(content.indexOf("\non:"), content.indexOf("\npermissions:"));
  assert.match(triggers, /\n  push:\n    branches: \[main\]\n/);
  assert.match(triggers, /\n  schedule:\n/);
  assert.doesNotMatch(triggers, /\n  pull_request:\n/);
  assert.doesNotMatch(triggers, /\n  merge_group:\n/);
  assert.match(content, /language: \[rust, javascript-typescript, actions\]/);
  assert.doesNotMatch(content, /\bpython\b/);
  assert.match(content, /build-mode: none/);
});

test("retry-ci.yml retries timed-out macOS CI runs safely from the default branch with a retry cap", async () => {
  const content = await readFile(new URL("retry-ci.yml", workflowsDir), "utf8");
  assert.match(
    content,
    /\non:\n  workflow_run:\n    workflows: \[CI\]\n    types: \[completed\]\n/,
    "Expected retry-ci.yml to trigger on completed CI workflow_run events",
  );
  assert.match(
    content,
    /github\.event\.workflow_run\.conclusion == 'failure' \|\| github\.event\.workflow_run\.conclusion == 'cancelled'/,
    "Expected retry-ci.yml to filter to failed or cancelled CI runs",
  );
  assert.match(
    content,
    /github\.event\.workflow_run\.run_attempt <= 2/,
    "Expected retry-ci.yml to cap automatic retries at 2",
  );
  assert.match(content, /\n    runs-on: ubuntu-/);
  assert.match(content, /\n      actions: write\n/);
  assert.match(content, /\n      checks: read\n/);
  assert.doesNotMatch(
    content,
    /ref:.*workflow_run\.head_/,
    "Expected retry-ci.yml never to check out untrusted PR head refs",
  );
  assert.match(content, /\bnode scripts\/retry-ci\.mjs\b/);
});
