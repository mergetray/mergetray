import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { classifyChanges, LANES } from "./ci-changes.mjs";

const execFileAsync = promisify(execFile);
const script = fileURLToPath(new URL("./ci-changes.mjs", import.meta.url));

const none = { rust: false, desktop: false, website: false, licenses: false };
const all = { rust: true, desktop: true, website: true, licenses: true };

test("lanes are rust, desktop, website, and licenses", () => {
  assert.deepEqual(LANES, ["rust", "desktop", "website", "licenses"]);
});

test("docs-only and repo-meta changes run nothing", () => {
  assert.deepEqual(
    classifyChanges([
      "README.md",
      "CONTRIBUTING.md",
      "CHANGELOG.md",
      "AGENTS.md",
      "CLAUDE.md",
      "docs/STATE-AND-EVENTS.md",
      ".github/ISSUE_TEMPLATE/bug.yml",
      ".github/PULL_REQUEST_TEMPLATE.md",
      ".github/dependabot.yml",
      ".github/release-drafter.yml",
    ]),
    none,
  );
  assert.deepEqual(classifyChanges([]), none);
});

test("Rust sources run only the Rust lane", () => {
  for (const file of [
    "crates/core/src/lib.rs",
    "crates/core/tests/core/main.rs",
    "apps/desktop/src-tauri/src/main.rs",
    "rustfmt.toml",
    "clippy.toml",
    ".cargo/config.toml",
    "rust-toolchain.toml",
  ]) {
    assert.deepEqual(classifyChanges([file]), { ...none, rust: true }, file);
  }
});

test("app icons run rust, desktop, and website lanes", () => {
  for (const file of [
    "apps/desktop/src-tauri/icons/icon.png",
    "apps/desktop/src-tauri/icons/128x128.png",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      { ...none, rust: true, desktop: true, website: true },
      file,
    );
  }
});

test("tauri.conf.json runs rust and website lanes", () => {
  assert.deepEqual(classifyChanges(["apps/desktop/src-tauri/tauri.conf.json"]), {
    ...none,
    rust: true,
    website: true,
  });
});

test("TypeScript bindings run the Rust lane (bindings_current) and the desktop lane", () => {
  assert.deepEqual(
    classifyChanges(["apps/desktop/src/bindings/Action.ts"]),
    { ...none, rust: true, desktop: true, website: true },
  );
});

test("desktop interface changes run desktop and website lanes, which share its Vite setup", () => {
  for (const file of [
    "apps/desktop/src/App.tsx",
    "apps/desktop/vite.config.ts",
    "apps/desktop/eslint.config.js",
    "apps/desktop/tsconfig.json",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      { ...none, desktop: true, website: true },
      file,
    );
  }
});

test("website, docs, scripts, and other workflows run the website lane", () => {
  for (const file of [
    "apps/website/index.html",
    "apps/docs/src/content/docs/guides.md",
    "scripts/build-website.mjs",
    "scripts/workflows.test.mjs",
    ".github/workflows/website.yml",
    ".github/workflows/build-macos.yml",
  ]) {
    assert.deepEqual(classifyChanges([file]), { ...none, website: true }, file);
  }
});

test("dependency manifests run the licenses lane and the notice tests with the lanes they build", () => {
  // The website lane's script tests check the generated notices' content.
  for (const file of [
    "Cargo.lock",
    "Cargo.toml",
    "crates/core/Cargo.toml",
    "apps/desktop/src-tauri/Cargo.toml",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      { ...none, rust: true, website: true, licenses: true },
      file,
    );
  }
  for (const file of [
    "package.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "apps/desktop/package.json",
    "apps/docs/package.json",
    "patches/dockview-core@8.11.1.patch",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      { ...none, desktop: true, website: true, licenses: true },
      file,
    );
  }
  assert.deepEqual(classifyChanges(["scripts/generate-third-party-licenses.mjs"]), {
    ...none,
    website: true,
    licenses: true,
  });
});

test("files the app bundles as resources run the Rust lane, which builds the bundle config", () => {
  assert.deepEqual(classifyChanges(["LICENSE"]), { ...none, rust: true });
  assert.deepEqual(classifyChanges(["NOTICE"]), { ...none, rust: true });
  // The notices are also checked by the licenses lane and the notice tests.
  assert.deepEqual(classifyChanges(["THIRD-PARTY-LICENSES.txt"]), {
    ...none,
    rust: true,
    website: true,
    licenses: true,
  });
});

test("shared CI config runs everything", () => {
  for (const file of [
    ".github/workflows/ci.yml",
    "scripts/check.sh",
    "scripts/ci-changes.mjs",
  ]) {
    assert.deepEqual(classifyChanges([file]), all, file);
  }
});

test("unrecognized files run everything rather than skip checks", () => {
  assert.deepEqual(classifyChanges(["new-tool/config.json"]), all);
  assert.deepEqual(classifyChanges(["apps/new-app/index.ts"]), all);
});

test("changes combine across files", () => {
  assert.deepEqual(
    classifyChanges(["README.md", "crates/core/src/lib.rs", "apps/docs/x.md"]),
    { ...none, rust: true, website: true },
  );
});

test("the command reads changed files from stdin and prints GitHub outputs", async () => {
  const child = execFileAsync("node", [script]);
  child.child.stdin.end("README.md\ncrates/core/src/lib.rs\n\n");
  const { stdout } = await child;
  assert.equal(
    stdout,
    "rust=true\ndesktop=false\nwebsite=false\nlicenses=false\n",
  );
});

test("the command runs every lane with --all", async () => {
  const { stdout } = await execFileAsync("node", [script, "--all"]);
  assert.equal(stdout, "rust=true\ndesktop=true\nwebsite=true\nlicenses=true\n");
});

test("the command keeps whitespace in file names, so an odd name isn't mistaken for a known one", async () => {
  const child = execFileAsync("node", [script]);
  child.child.stdin.end("README.md \n");
  const { stdout } = await child;
  assert.equal(stdout, "rust=true\ndesktop=true\nwebsite=true\nlicenses=true\n");
});
