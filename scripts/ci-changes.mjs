// Decides which CI lanes a pull request needs from the files it changes.
//
//   git diff --name-only HEAD^1 HEAD | node scripts/ci-changes.mjs >> "$GITHUB_OUTPUT"
//   node scripts/ci-changes.mjs --all >> "$GITHUB_OUTPUT"
//
// Prints one `lane=true|false` line per lane. Each lane matches a
// `./scripts/check.sh --lane` and a job in .github/workflows/ci.yml.
// A file no rule recognizes runs every lane: an unknown file never skips checks.
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

export const LANES = ["rust", "desktop", "website", "licenses"];

const EVERYTHING = new Set(LANES);

// The first rule that matches a file decides its lanes.
const RULES = [
  // Shared CI configuration: a change here could break any lane.
  [/^\.github\/workflows\/ci\.yml$/, EVERYTHING],
  [/^scripts\/(check\.sh|ci-changes\.mjs)$/, EVERYTHING],

  // Dependency manifests change what gets built and the license file, whose
  // content the website lane's script tests check.
  [/(^|\/)Cargo\.(toml|lock)$/, ["rust", "website", "licenses"]],
  [
    /^(package\.json|pnpm-lock\.yaml|pnpm-workspace\.yaml|patches\/.*|apps\/[^/]+\/package\.json)$/,
    ["desktop", "website", "licenses"],
  ],
  // The app bundles these as resources (tauri.conf.json), so the Rust build
  // needs them.
  [/^THIRD-PARTY-LICENSES\.txt$/, ["rust", "website", "licenses"]],
  [/^(LICENSE|NOTICE)$/, ["rust"]],
  [/^scripts\/generate-third-party-licenses\.mjs$/, ["website", "licenses"]],

  // Rust, and the bindings the Rust tests regenerate (bindings_current).
  [/^apps\/desktop\/src\/bindings\//, ["rust", "desktop", "website"]],
  // The desktop app and docs site both use the app icons.
  [/^apps\/desktop\/src-tauri\/icons\//, ["rust", "desktop", "website"]],
  // Script tests in the website lane assert tauri.conf.json bundles license notices.
  [/^apps\/desktop\/src-tauri\/tauri\.conf\.json$/, ["rust", "website"]],
  [
    /^(crates\/|apps\/desktop\/src-tauri\/|\.cargo\/|(rust-toolchain|rustfmt|clippy)\.toml$)/,
    ["rust"],
  ],

  // The website builds with the desktop app's Vite setup and imports its source.
  [/^apps\/desktop\//, ["desktop", "website"]],
  [/^apps\/(website|docs)\//, ["website"]],
  // Script tests cover the scripts and the other workflows.
  [/^(scripts\/|\.github\/workflows\/)/, ["website"]],

  // Documentation and repository metadata need no checks.
  [/^docs\//, []],
  [/^\.github\//, []],
  [
    /^(README|CONTRIBUTING|CHANGELOG|AGENTS|CLAUDE|SECURITY)\.md$/,
    [],
  ],
];

export function classifyChanges(files) {
  const lanes = new Set();
  for (const file of files) {
    const rule = RULES.find(([pattern]) => pattern.test(file));
    for (const lane of rule ? rule[1] : EVERYTHING) lanes.add(lane);
  }
  return Object.fromEntries(LANES.map((lane) => [lane, lanes.has(lane)]));
}

function main(args) {
  let lanes;
  if (args.length === 1 && args[0] === "--all") {
    lanes = Object.fromEntries(LANES.map((lane) => [lane, true]));
  } else if (args.length === 0) {
    // Keep spaces: they're part of a file name, and an unrecognized name must
    // run every lane. Git quotes names with unusual characters, which likewise
    // match no rule.
    const files = readFileSync(0, "utf8")
      .split("\n")
      .filter((line) => line !== "");
    lanes = classifyChanges(files);
  } else {
    process.stderr.write("Usage: node scripts/ci-changes.mjs [--all] < files\n");
    process.exit(2);
  }
  for (const lane of LANES) {
    process.stdout.write(`${lane}=${lanes[lane]}\n`);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main(process.argv.slice(2));
}
