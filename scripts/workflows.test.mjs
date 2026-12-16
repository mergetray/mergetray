import { test } from "node:test";
import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";

const workflowsDir = new URL("../.github/workflows/", import.meta.url);
const pinnedUses = /^[^@\s]+@[0-9a-f]{40}$/;

test("all GitHub Actions in .github/workflows are pinned to full 40-character commit SHAs", async () => {
  const entries = (await readdir(workflowsDir)).filter(
    (name) => name.endsWith(".yml") || name.endsWith(".yaml"),
  );
  assert.ok(entries.length > 0, "Expected at least one workflow file");

  const unpinned = [];
  for (const name of entries.sort()) {
    const content = await readFile(new URL(name, workflowsDir), "utf8");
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

test("build-macos.yml guards signing to mergetray/mergetray main and uses the 0.3.N updater version scheme", async () => {
  const content = await readFile(
    new URL("build-macos.yml", workflowsDir),
    "utf8",
  );
  assert.match(
    content,
    /\n  build:\n    if: github\.repository == 'mergetray\/mergetray' && github\.ref == 'refs\/heads\/main'\n/,
    "Expected build-macos.yml build job to guard signing to mergetray/mergetray refs/heads/main",
  );
  assert.ok(
    !content.includes("0.2.${process.env.GITHUB_RUN_NUMBER}"),
    "Expected build-macos.yml to stop emitting 0.2.N versions",
  );
  const matches = content.match(/0\.3\.\$\{process\.env\.GITHUB_RUN_NUMBER\}/g);
  assert.equal(
    matches?.length,
    2,
    "Expected build-macos.yml to use 0.3.${process.env.GITHUB_RUN_NUMBER} for both target-version.json and release.json",
  );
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

test("ci.yml keeps the required `check` status as a gate over lanes chosen by changed files", async () => {
  const content = await readFile(new URL("ci.yml", workflowsDir), "utf8");
  const { LANES } = await import("./ci-changes.mjs");

  // A top-level paths filter would leave skipped PRs waiting for `check` forever.
  const triggers = content.slice(content.indexOf("\non:"), content.indexOf("\npermissions:"));
  assert.doesNotMatch(triggers, /paths(-ignore)?:/);

  assert.match(content, /\n  changes:\n    runs-on: ubuntu-/);
  for (const lane of LANES) {
    assert.match(
      content,
      new RegExp(`\\n  ${lane}:\\n    needs: changes\\n    if: needs\\.changes\\.outputs\\.${lane} == 'true'\\n`),
      `Expected a ${lane} job gated on the changes job`,
    );
    assert.match(
      content,
      new RegExp(`\\./scripts/check\\.sh --lane ${lane}\\n`),
      `Expected the ${lane} job to run ./scripts/check.sh --lane ${lane}`,
    );
    const job = content.slice(content.indexOf(`\n  ${lane}:\n`));
    const runner = job.match(/\n    runs-on: (\S+)/)?.[1];
    assert.ok(
      lane === "rust-desktop" ? runner?.startsWith("macos-") : runner?.startsWith("ubuntu-"),
      `Unexpected runner for ${lane}: ${runner}`,
    );
  }

  assert.match(
    content,
    new RegExp(
      `\\n  check:\\n    if: always\\(\\)\\n    needs: \\[changes, ${LANES.join(", ")}\\]\\n    runs-on: ubuntu-`,
    ),
    "Expected a `check` gate job that always runs after every lane",
  );
});
