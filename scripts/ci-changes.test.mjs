import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { classifyChanges, LANES } from "./ci-changes.mjs";

const execFileAsync = promisify(execFile);
const script = fileURLToPath(new URL("./ci-changes.mjs", import.meta.url));

const none = {
  "rust-core": false,
  "rust-desktop": false,
  desktop: false,
  website: false,
  licenses: false,
};
const all = {
  "rust-core": true,
  "rust-desktop": true,
  desktop: true,
  website: true,
  licenses: true,
};

test("lanes are rust-core, rust-desktop, desktop, website, and licenses", () => {
  assert.deepEqual(LANES, [
    "rust-core",
    "rust-desktop",
    "desktop",
    "website",
    "licenses",
  ]);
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

test("pure core Rust sources run only the Linux rust-core lane", () => {
  for (const file of [
    "crates/types/src/lib.rs",
    "crates/tools/src/lib.rs",
    "crates/protocols/src/lib.rs",
    "crates/core/src/lib.rs",
    "crates/core/tests/core/main.rs",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      { ...none, "rust-core": true },
      file,
    );
  }
});

test("desktop-specific Rust sources run only the macOS rust-desktop lane", () => {
  assert.deepEqual(classifyChanges(["apps/desktop/src-tauri/src/main.rs"]), {
    ...none,
    "rust-desktop": true,
  });
});

test("shared Rust toolchain and lint config runs both Rust lanes", () => {
  for (const file of [
    "rustfmt.toml",
    "clippy.toml",
    ".cargo/config.toml",
    "rust-toolchain.toml",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      { ...none, "rust-core": true, "rust-desktop": true },
      file,
    );
  }
});

test("app icons run rust-desktop, desktop, and website lanes", () => {
  for (const file of [
    "apps/desktop/src-tauri/icons/icon.png",
    "apps/desktop/src-tauri/icons/128x128.png",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      { ...none, "rust-desktop": true, desktop: true, website: true },
      file,
    );
  }
});

test("tauri.conf.json runs rust-desktop and website lanes", () => {
  assert.deepEqual(classifyChanges(["apps/desktop/src-tauri/tauri.conf.json"]), {
    ...none,
    "rust-desktop": true,
    website: true,
  });
});

test("TypeScript bindings run the rust-core lane (bindings_current) and the desktop lane", () => {
  assert.deepEqual(
    classifyChanges(["apps/desktop/src/bindings/Action.ts"]),
    { ...none, "rust-core": true, desktop: true, website: true },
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
    ".github/workflows/promote-release.yml",
    ".github/workflows/preview-macos.yml",
    ".github/actions/build-macos-app/action.yml",
  ]) {
    assert.deepEqual(classifyChanges([file]), { ...none, website: true }, file);
  }
});

test("dependency manifests run the licenses lane and the notice tests with the lanes they build", () => {
  // The website lane's script tests check the generated notices' content.
  for (const file of [
    "Cargo.lock",
    "Cargo.toml",
    "crates/types/Cargo.toml",
    "crates/tools/Cargo.toml",
    "crates/protocols/Cargo.toml",
    "crates/core/Cargo.toml",
  ]) {
    assert.deepEqual(
      classifyChanges([file]),
      {
        ...none,
        "rust-core": true,
        "rust-desktop": true,
        website: true,
        licenses: true,
      },
      file,
    );
  }
  assert.deepEqual(classifyChanges(["apps/desktop/src-tauri/Cargo.toml"]), {
    ...none,
    "rust-desktop": true,
    website: true,
    licenses: true,
  });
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

test("files the app bundles as resources run the rust-desktop lane, which builds the bundle config", () => {
  assert.deepEqual(classifyChanges(["LICENSE"]), {
    ...none,
    "rust-desktop": true,
  });
  assert.deepEqual(classifyChanges(["NOTICE"]), {
    ...none,
    "rust-desktop": true,
  });
  // The notices are also checked by the licenses lane and the notice tests.
  assert.deepEqual(classifyChanges(["THIRD-PARTY-LICENSES.txt"]), {
    ...none,
    "rust-desktop": true,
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
    { ...none, "rust-core": true, website: true },
  );
});

test("the command reads changed files from stdin and prints GitHub outputs", async () => {
  const child = execFileAsync("node", [script]);
  child.child.stdin.end("README.md\ncrates/core/src/lib.rs\n\n");
  const { stdout } = await child;
  assert.equal(
    stdout,
    "rust-core=true\nrust-desktop=false\ndesktop=false\nwebsite=false\nlicenses=false\n",
  );
});

test("the command runs every lane with --all", async () => {
  const { stdout } = await execFileAsync("node", [script, "--all"]);
  assert.equal(
    stdout,
    "rust-core=true\nrust-desktop=true\ndesktop=true\nwebsite=true\nlicenses=true\n",
  );
});

test("the command keeps whitespace in file names, so an odd name isn't mistaken for a known one", async () => {
  const child = execFileAsync("node", [script]);
  child.child.stdin.end("README.md \n");
  const { stdout } = await child;
  assert.equal(
    stdout,
    "rust-core=true\nrust-desktop=true\ndesktop=true\nwebsite=true\nlicenses=true\n",
  );
});

test("files both Rust and the desktop app read run both lanes", () => {
  // The skin source checks share their cases; the skin worker's policy is read by Rust and Vite.
  assert.deepEqual(classifyChanges(["crates/core/src/dingus_skins/source_cases.json"]), {
    ...none,
    "rust-core": true,
    desktop: true,
  });
  assert.deepEqual(classifyChanges(["apps/desktop/skin-worker-csp.txt"]), {
    ...none,
    "rust-desktop": true,
    desktop: true,
    website: true,
  });
});
