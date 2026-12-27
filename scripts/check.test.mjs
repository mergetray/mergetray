import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { chmod, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";

const execFileAsync = promisify(execFile);
const repoRoot = fileURLToPath(new URL("../", import.meta.url));
const checkScript = join(repoRoot, "scripts/check.sh");

function cleanEnv(overrides = {}) {
  const env = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (value === undefined) continue;
    if (
      key === "CI" ||
      key === "CARGO_BUILD_JOBS" ||
      key === "RUST_TEST_THREADS" ||
      key.startsWith("CHECK_") ||
      key.startsWith("_MERGETRAY_")
    ) {
      continue;
    }
    env[key] = value;
  }
  return { ...env, ...overrides };
}

async function withFakeSysctl(cores, fn, { memoryGb = 64 } = {}) {
  const dir = await mkdtemp(join(tmpdir(), "mt-check-test-"));
  const sysctlPath = join(dir, "sysctl");
  const memBytes = BigInt(memoryGb) * 1024n * 1024n * 1024n;
  await writeFile(
    sysctlPath,
    `#!/bin/sh
if [ "$1" = "-n" ] && [ "$2" = "hw.ncpu" ]; then
  echo ${cores}
  exit 0
fi
if [ "$1" = "-n" ] && [ "$2" = "hw.memsize" ]; then
  echo ${memBytes}
  exit 0
fi
exec /usr/sbin/sysctl "$@"
`,
    "utf8",
  );
  await chmod(sysctlPath, 0o755);
  // Report macOS unless a test sets FAKE_UNAME, so these tests also run on Linux.
  const unamePath = join(dir, "uname");
  await writeFile(
    unamePath,
    `#!/bin/sh
if [ "$1" = "-s" ]; then
  echo "\${FAKE_UNAME:-Darwin}"
  exit 0
fi
exec /usr/bin/uname "$@"
`,
    "utf8",
  );
  await chmod(unamePath, 0o755);
  const lockFile = join(dir, "check.lock");
  const path = `${dir}:${process.env.PATH ?? "/usr/bin:/bin"}`;
  try {
    return await fn({ dir, lockFile, path });
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

function parsePlan(stdout) {
  const plan = {};
  for (const line of stdout.trim().split(/\r?\n/)) {
    const idx = line.indexOf("=");
    if (idx === -1) continue;
    plan[line.slice(0, idx)] = line.slice(idx + 1);
  }
  return plan;
}

async function runPlan({ path, lockFile, extraEnv = {}, args = [] }) {
  const { stdout, stderr } = await execFileAsync(
    checkScript,
    [...args, "--print-plan"],
    {
      cwd: repoRoot,
      timeout: 10_000,
      env: cleanEnv({
        PATH: path,
        CHECK_LOCK_FILE: lockFile,
        ...extraEnv,
      }),
    },
  );
  return { plan: parsePlan(stdout), stderr };
}

function slotPath(lockFile, slot) {
  return slot === 1 ? lockFile : `${lockFile}.${slot}`;
}

function holdLock(filePath) {
  return new Promise((resolve, reject) => {
    const child = spawn(
      "perl",
      [
        "-e",
        'use Fcntl qw(:flock SEEK_SET); open(my $fh, "+>>", $ARGV[0]) or die $!; flock($fh, LOCK_EX) or die $!; truncate($fh, 0); seek($fh, 0, SEEK_SET); syswrite($fh, "$$\\n"); $|=1; print "LOCKED\\n"; scalar <STDIN>;',
        filePath,
      ],
      { stdio: ["pipe", "pipe", "pipe"] },
    );
    let out = "";
    let err = "";
    child.stdout.on("data", (chunk) => {
      out += chunk.toString();
      if (out.includes("LOCKED")) {
        resolve({
          release: () =>
            new Promise((done) => {
              child.once("exit", () => done());
              child.stdin.end();
            }),
        });
      }
    });
    child.stderr.on("data", (chunk) => {
      err += chunk.toString();
    });
    child.once("error", reject);
    child.once("exit", (code) => {
      if (!out.includes("LOCKED")) {
        reject(new Error(`lock holder exited early (${code}): ${err}`));
      }
    });
  });
}

test("defaults max_concurrent by core count and sizes solo budgets cleanly", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const { plan } = await runPlan(ctx);
    assert.equal(plan.MAX_CONCURRENT, "1");
    assert.equal(plan.ACTIVE_SLOTS, "1");
    assert.equal(plan.BUDGET, "6");
    assert.equal(plan.CARGO_BUILD_JOBS, "4");
    assert.equal(plan.JS_JOBS, "2");
    assert.equal(plan.RUST_TEST_THREADS, "4");
  });

  await withFakeSysctl(16, async (ctx) => {
    const { plan } = await runPlan(ctx);
    assert.equal(plan.MAX_CONCURRENT, "2");
    assert.equal(plan.ACTIVE_SLOTS, "1");
    assert.equal(plan.BUDGET, "8");
    assert.equal(plan.CARGO_BUILD_JOBS, "6");
    assert.equal(plan.JS_JOBS, "2");
    assert.equal(plan.RUST_TEST_THREADS, "6");
  });

  await withFakeSysctl(28, async (ctx) => {
    const { plan } = await runPlan(ctx);
    assert.equal(plan.MAX_CONCURRENT, "3");
    assert.equal(plan.ACTIVE_SLOTS, "1");
    assert.equal(plan.LOCK_SLOT, "1");
    assert.equal(plan.BUDGET, "14");
    assert.equal(plan.CARGO_BUILD_JOBS, "11");
    assert.equal(plan.JS_JOBS, "3");
    assert.equal(plan.RUST_TEST_THREADS, "10");
  });
});

test("scales concurrent runs on 28 cores so total test threads stay <= 12", async () => {
  await withFakeSysctl(28, async (ctx) => {
    const holder1 = await holdLock(slotPath(ctx.lockFile, 1));
    try {
      const twoActive = await runPlan(ctx);
      assert.equal(twoActive.plan.LOCK_SLOT, "2");
      assert.equal(twoActive.plan.ACTIVE_SLOTS, "2");
      assert.equal(twoActive.plan.BUDGET, "10");
      assert.equal(twoActive.plan.CARGO_BUILD_JOBS, "8");
      assert.equal(twoActive.plan.JS_JOBS, "2");
      assert.equal(twoActive.plan.RUST_TEST_THREADS, "6");

      const holder2 = await holdLock(slotPath(ctx.lockFile, 2));
      try {
        const threeActive = await runPlan(ctx);
        assert.equal(threeActive.plan.LOCK_SLOT, "3");
        assert.equal(threeActive.plan.ACTIVE_SLOTS, "3");
        assert.equal(threeActive.plan.BUDGET, "7");
        assert.equal(threeActive.plan.CARGO_BUILD_JOBS, "5");
        assert.equal(threeActive.plan.JS_JOBS, "2");
        assert.equal(threeActive.plan.RUST_TEST_THREADS, "4");
      } finally {
        await holder2.release();
      }
    } finally {
      await holder1.release();
    }
  });
});

test("waits when all slots are busy and wakes up as soon as any slot frees", async () => {
  await withFakeSysctl(28, async (ctx) => {
    const holder1 = await holdLock(slotPath(ctx.lockFile, 1));
    const holder2 = await holdLock(slotPath(ctx.lockFile, 2));
    const holder3 = await holdLock(slotPath(ctx.lockFile, 3));
    try {
      const child = spawn(checkScript, ["--print-plan"], {
        cwd: repoRoot,
        env: cleanEnv({
          PATH: ctx.path,
          CHECK_LOCK_FILE: ctx.lockFile,
        }),
        stdio: ["ignore", "pipe", "pipe"],
      });
      let stdout = "";
      let stderr = "";
      child.stdout.on("data", (chunk) => {
        stdout += chunk.toString();
      });
      child.stderr.on("data", (chunk) => {
        stderr += chunk.toString();
      });

      // Wait until the script reports it is waiting on the busy pool.
      await new Promise((resolve, reject) => {
        const timer = setTimeout(
          () => reject(new Error(`Timed out waiting for lock message; stderr=${stderr}`)),
          5000,
        );
        child.stderr.on("data", () => {
          if (stderr.includes("Waiting for a check.sh slot")) {
            clearTimeout(timer);
            resolve();
          }
        });
      });

      // Release slot 2 (not slot 1) to verify there is no head-of-line blocking on slot 1.
      await holder2.release();

      const exitCode = await new Promise((resolve, reject) => {
        child.once("error", reject);
        child.once("exit", resolve);
      });
      assert.equal(exitCode, 0, `stderr: ${stderr}`);
      const plan = parsePlan(stdout);
      assert.equal(plan.LOCK_SLOT, "2");
      assert.equal(plan.ACTIVE_SLOTS, "3");
      assert.equal(plan.RUST_TEST_THREADS, "4");
    } finally {
      await holder1.release();
      await holder3.release();
    }
  });
});

test("CHECK_NO_LOCK=1 bypasses busy slots and CI=1 uses full cores without locking", async () => {
  await withFakeSysctl(28, async (ctx) => {
    const holder1 = await holdLock(slotPath(ctx.lockFile, 1));
    try {
      const noLock = await runPlan({
        ...ctx,
        extraEnv: { CHECK_MAX_CONCURRENT: "1", CHECK_NO_LOCK: "1" },
      });
      assert.equal(noLock.plan.LOCK_SLOT, "none");
      assert.equal(noLock.plan.BUDGET, "21");

      const ci = await runPlan({
        ...ctx,
        extraEnv: { CI: "1" },
      });
      assert.equal(ci.plan.LOCK_SLOT, "none");
      assert.equal(ci.plan.BUDGET, "28");
      assert.equal(ci.plan.CARGO_BUILD_JOBS, "28");
      assert.equal(ci.plan.JS_JOBS, "14");
      assert.equal(ci.plan.RUST_TEST_THREADS, "10");
    } finally {
      await holder1.release();
    }
  });
});

test("honors explicit CHECK_MAX_CONCURRENT, CARGO_BUILD_JOBS, RUST_TEST_THREADS, and validates inputs", async () => {
  await withFakeSysctl(28, async (ctx) => {
    const overridden = await runPlan({
      ...ctx,
      extraEnv: {
        CHECK_MAX_CONCURRENT: "2",
        CHECK_CPU_PERCENT: "100",
        CARGO_BUILD_JOBS: "9",
        RUST_TEST_THREADS: "7",
      },
    });
    assert.equal(overridden.plan.MAX_CONCURRENT, "2");
    assert.equal(overridden.plan.BUDGET, "28");
    assert.equal(overridden.plan.CARGO_BUILD_JOBS, "9");
    assert.equal(overridden.plan.RUST_TEST_THREADS, "7");

    await assert.rejects(
      runPlan({ ...ctx, extraEnv: { CHECK_MAX_CONCURRENT: "0" } }),
      (error) => error.code === 2 && /CHECK_MAX_CONCURRENT/.test(error.stderr),
    );
    await assert.rejects(
      runPlan({ ...ctx, extraEnv: { CHECK_MAX_CONCURRENT: "nope" } }),
      (error) => error.code === 2 && /CHECK_MAX_CONCURRENT/.test(error.stderr),
    );
    await assert.rejects(
      runPlan({ ...ctx, extraEnv: { CHECK_CPU_PERCENT: "0" } }),
      (error) => error.code === 2 && /CHECK_CPU_PERCENT/.test(error.stderr),
    );
  });
});

async function waitForFile(filePath, timeoutMs = 5000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      return await readFile(filePath, "utf8");
    } catch {
      await new Promise((r) => setTimeout(r, 25));
    }
  }
  throw new Error(`Timed out waiting for ${filePath}`);
}

test("staggered runs: solo starter keeps initial build jobs while scaling test threads when others join", async () => {
  await withFakeSysctl(28, async (ctx) => {
    const clippyStarted = join(ctx.dir, "clippy-started");
    const continueClippy = join(ctx.dir, "continue-clippy");
    const cargoTestEnv = join(ctx.dir, "cargo-test-env");

    const fakeCargo = join(ctx.dir, "cargo");
    await writeFile(
      fakeCargo,
      `#!/bin/sh
case "$1" in
  fmt) exit 0 ;;
  clippy)
    : > "${clippyStarted}"
    i=0
    while [ ! -f "${continueClippy}" ] && [ "$i" -lt 200 ]; do
      sleep 0.05
      i=$((i + 1))
    done
    exit 0
    ;;
  test)
    printf 'CARGO_BUILD_JOBS=%s\\nRUST_TEST_THREADS=%s\\n' "$CARGO_BUILD_JOBS" "$RUST_TEST_THREADS" > "${cargoTestEnv}"
    exit 0
    ;;
  *) exit 0 ;;
esac
`,
      "utf8",
    );
    await chmod(fakeCargo, 0o755);

    for (const tool of ["pnpm", "node", "git"]) {
      const toolPath = join(ctx.dir, tool);
      await writeFile(toolPath, "#!/bin/sh\nexit 0\n", "utf8");
      await chmod(toolPath, 0o755);
    }

    // Run A starts solo on 28 cores and pauses in clippy.
    const runA = spawn(checkScript, [], {
      cwd: repoRoot,
      env: cleanEnv({
        PATH: ctx.path,
        CHECK_LOCK_FILE: ctx.lockFile,
      }),
      stdio: ["ignore", "pipe", "pipe"],
    });
    let aStdout = "";
    let aStderr = "";
    runA.stdout.on("data", (chunk) => {
      aStdout += chunk.toString();
    });
    runA.stderr.on("data", (chunk) => {
      aStderr += chunk.toString();
    });

    let holderB;
    let holderC;
    try {
      await waitForFile(clippyStarted);

      // Run A wrote its PID into slot 1 so others can count it without locking slot 1.
      const slot1Pid = (await readFile(slotPath(ctx.lockFile, 1), "utf8")).trim();
      assert.match(slot1Pid, /^\d+$/);

      // Run B joins while A is running: sees 2 active slots.
      const runB = await runPlan(ctx);
      assert.equal(runB.plan.LOCK_SLOT, "2");
      assert.equal(runB.plan.ACTIVE_SLOTS, "2");
      assert.equal(runB.plan.BUDGET, "10");
      assert.equal(runB.plan.CARGO_BUILD_JOBS, "8");
      assert.equal(runB.plan.JS_JOBS, "2");
      assert.equal(runB.plan.RUST_TEST_THREADS, "6");

      // Hold slot 2, then run C joins: sees 3 active slots.
      holderB = await holdLock(slotPath(ctx.lockFile, 2));
      const runC = await runPlan(ctx);
      assert.equal(runC.plan.LOCK_SLOT, "3");
      assert.equal(runC.plan.ACTIVE_SLOTS, "3");
      assert.equal(runC.plan.BUDGET, "7");
      assert.equal(runC.plan.CARGO_BUILD_JOBS, "5");
      assert.equal(runC.plan.JS_JOBS, "2");
      assert.equal(runC.plan.RUST_TEST_THREADS, "4");

      // Keep slots 2 and 3 busy while A finishes clippy and enters cargo test.
      holderC = await holdLock(slotPath(ctx.lockFile, 3));
      await writeFile(continueClippy, "go\n", "utf8");

      const exitCode = await new Promise((resolve, reject) => {
        runA.once("error", reject);
        runA.once("exit", resolve);
      });
      assert.equal(exitCode, 0, `runA failed:\nstdout:\n${aStdout}\nstderr:\n${aStderr}`);

      // Run A started solo (11 cargo jobs, 3 JS workers), kept CARGO_BUILD_JOBS=11,
      // and scaled RUST_TEST_THREADS down from 10 to 4 when it reached cargo test.
      assert.match(aStdout, /slot 1\/3, 1 active; Rust: 11 jobs, JS: 3 workers/);
      const observed = parsePlan(await readFile(cargoTestEnv, "utf8"));
      assert.equal(observed.CARGO_BUILD_JOBS, "11");
      assert.equal(observed.RUST_TEST_THREADS, "4");
    } finally {
      await writeFile(continueClippy, "go\n", "utf8").catch(() => {});
      if (holderC) await holderC.release();
      if (holderB) await holderB.release();
      if (runA.exitCode === null) {
        runA.kill("SIGTERM");
        await new Promise((resolve) => runA.once("exit", resolve));
      }
    }
  });
});

test("ignores stale dead PIDs in unlocked slot files and clears slot file on exit", async () => {
  await withFakeSysctl(28, async (ctx) => {
    // Spawn a short-lived process to get a guaranteed-dead PID.
    const deadPid = await new Promise((resolve, reject) => {
      const child = spawn("sh", ["-c", "exit 0"]);
      const pid = child.pid;
      child.once("error", reject);
      child.once("exit", () => resolve(pid));
    });
    await writeFile(slotPath(ctx.lockFile, 2), `${deadPid}\n`, "utf8");

    const { plan } = await runPlan(ctx);
    assert.equal(plan.LOCK_SLOT, "1");
    assert.equal(plan.ACTIVE_SLOTS, "1");
    assert.equal(plan.BUDGET, "14");

    // Slot 1 file should be cleared after check.sh exits cleanly.
    const slot1After = await readFile(slotPath(ctx.lockFile, 1), "utf8");
    assert.equal(slot1After, "");
  });
});

// Fake cargo, pnpm, node, and git that log each call and succeed.
async function withFakeTools(ctx) {
  const log = join(ctx.dir, "calls.log");
  for (const tool of ["cargo", "pnpm", "node", "git"]) {
    const toolPath = join(ctx.dir, tool);
    await writeFile(
      toolPath,
      `#!/bin/sh\necho "${tool} $*" >> "${log}"\nexit 0\n`,
      "utf8",
    );
    await chmod(toolPath, 0o755);
  }
  return async () => {
    try {
      return (await readFile(log, "utf8")).trim().split("\n");
    } catch {
      return [];
    }
  };
}

async function runCheck(ctx, args, { os = "Darwin", ci = false, extraEnv = {} } = {}) {
  try {
    const { stdout, stderr } = await execFileAsync(checkScript, args, {
      cwd: repoRoot,
      timeout: 20_000,
      env: cleanEnv({
        PATH: ctx.path,
        CHECK_LOCK_FILE: ctx.lockFile,
        FAKE_UNAME: os,
        ...(ci ? { CI: "1" } : {}),
        ...extraEnv,
      }),
    });
    return { code: 0, stdout, stderr };
  } catch (error) {
    if (typeof error.code !== "number") throw error;
    return { code: error.code, stdout: error.stdout, stderr: error.stderr };
  }
}

test("--lane desktop runs only the desktop checks and works off macOS", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withFakeTools(ctx);
    const result = await runCheck(ctx, ["--lane", "desktop"], { os: "Linux" });
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    assert.deepEqual(
      log.map((line) => line.split(" ").slice(0, 3).join(" ")),
      [
        "pnpm exec tsc",
        "pnpm exec vite",
        "pnpm exec eslint",
        "pnpm exec prettier",
        "pnpm exec vitest",
      ],
    );
    assert.match(result.stdout, /All checks passed/);
  });
});

test("--lane website runs the website build and script tests", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withFakeTools(ctx);
    const result = await runCheck(ctx, ["--lane=website"], { os: "Linux" });
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    assert.equal(log.length, 2, log.join("\n"));
    assert.match(log[0], /^node scripts\/build-website\.mjs$/);
    assert.match(log[1], /^node --test .*scripts\/check\.test\.mjs/);
  });
});

test("--lane licenses runs only the license check", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withFakeTools(ctx);
    const result = await runCheck(ctx, ["--lane", "licenses"], { os: "Linux" });
    assert.equal(result.code, 0, result.stderr);
    assert.deepEqual(await calls(), [
      "node scripts/generate-third-party-licenses.mjs --check",
    ]);
  });
});

test("--lane rustfmt runs only rustfmt and works off macOS", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withFakeTools(ctx);
    const result = await runCheck(ctx, ["--lane", "rustfmt"], { os: "Linux" });
    assert.equal(result.code, 0, result.stderr);
    assert.deepEqual(await calls(), ["cargo fmt --all --check"]);
    assert.match(result.stdout, /All checks passed/);
  });
});

test("--lane rust runs the Rust checks and the bindings check on macOS", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withFakeTools(ctx);
    const result = await runCheck(ctx, ["--lane", "rust"]);
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    assert.deepEqual(
      log.map((line) => line.split(" ").slice(0, 2).join(" ")),
      ["cargo fmt", "cargo clippy", "cargo test", "git diff", "git ls-files"],
    );
    assert.match(result.stdout, /bindings are committed and current/);
  });
});

test("--lane rust-core runs mergetray-types, mergetray-tools, mergetray-protocols, and mergetray-core checks and bindings verification on Linux and macOS", async () => {
  for (const os of ["Linux", "Darwin"]) {
    await withFakeSysctl(8, async (ctx) => {
      const calls = await withFakeTools(ctx);
      const result = await runCheck(ctx, ["--lane", "rust-core"], { os });
      assert.equal(result.code, 0, `${os}: ${result.stderr}`);
      const log = await calls();
      assert.deepEqual(
        log.map((line) => line.split(" ").slice(0, 2).join(" ")),
        ["cargo fmt", "cargo clippy", "cargo test", "git diff", "git ls-files"],
        os,
      );
      assert.match(log[1], /-p mergetray-types -p mergetray-tools -p mergetray-protocols -p mergetray-core --all-targets --locked/);
      assert.match(log[2], /-p mergetray-types -p mergetray-tools -p mergetray-protocols -p mergetray-core --locked --quiet/);
      assert.match(result.stdout, /bindings are committed and current/);
    });
  }
});

test("--lane rust-desktop runs mergetray-desktop checks without bindings verification on macOS", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withFakeTools(ctx);
    const result = await runCheck(ctx, ["--lane", "rust-desktop"]);
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    assert.deepEqual(
      log.map((line) => line.split(" ").slice(0, 2).join(" ")),
      ["cargo fmt", "cargo clippy", "cargo test"],
    );
    assert.match(log[1], /-p mergetray-desktop --all-targets --locked/);
    assert.match(log[2], /-p mergetray-desktop --locked --quiet/);
    assert.doesNotMatch(result.stdout, /bindings are committed and current/);
  });
});

test("desktop Rust lanes and the full run require macOS; rust-core requires macOS or Linux", async () => {
  await withFakeSysctl(8, async (ctx) => {
    await withFakeTools(ctx);
    for (const args of [
      [],
      ["--lane", "rust"],
      ["--lane", "rust-desktop"],
      ["--lane", "desktop", "--lane", "rust-desktop"],
    ]) {
      const result = await runCheck(ctx, args, { os: "Linux" });
      assert.equal(result.code, 1, args.join(" "));
      assert.match(result.stderr, /macOS only/);
    }
    const unsupportedCore = await runCheck(ctx, ["--lane", "rust-core"], {
      os: "FreeBSD",
    });
    assert.equal(unsupportedCore.code, 1);
    assert.match(unsupportedCore.stderr, /macOS and Linux only/);
  });
});

test("rejects unknown lanes", async () => {
  await withFakeSysctl(8, async (ctx) => {
    for (const args of [["--lane", "nope"], ["--lane"], ["--nope"]]) {
      const result = await runCheck(ctx, args);
      assert.equal(result.code, 2, args.join(" "));
      assert.match(result.stderr, /Usage/);
    }
  });
});

test("a failing lane step fails the run and is named in the summary", async () => {
  await withFakeSysctl(8, async (ctx) => {
    await withFakeTools(ctx);
    await writeFile(join(ctx.dir, "pnpm"), "#!/bin/sh\nexit 1\n", "utf8");
    const result = await runCheck(ctx, ["--lane", "desktop", "--lane", "licenses"], {
      os: "Linux",
    });
    assert.equal(result.code, 1);
    assert.match(result.stderr, /Failed:.*\n  typecheck\n/);
    // Later lanes still run, so one CI job reports every failing lane.
    assert.match(result.stdout, /third-party licenses are current/);
  });
});

test("stopping a --lane run stops its running step and frees the lock", async () => {
  await withFakeSysctl(8, async (ctx) => {
    await withFakeTools(ctx);
    const pidFile = join(ctx.dir, "pnpm.pid");
    await writeFile(
      join(ctx.dir, "pnpm"),
      // Rename into place, so the test never reads a half-written file.
      `#!/bin/sh\necho $$ > "${pidFile}.tmp"\nmv "${pidFile}.tmp" "${pidFile}"\nexec sleep 30\n`,
      "utf8",
    );
    const run = spawn(checkScript, ["--lane", "desktop"], {
      cwd: repoRoot,
      env: cleanEnv({
        PATH: ctx.path,
        CHECK_LOCK_FILE: ctx.lockFile,
        FAKE_UNAME: "Linux",
      }),
      stdio: ["ignore", "ignore", "ignore"],
    });
    const exited = new Promise((resolve) => run.once("exit", resolve));
    try {
      const stepPid = Number((await waitForFile(pidFile)).trim());
      assert.ok(Number.isInteger(stepPid) && stepPid > 0, `bad step PID: ${stepPid}`);
      const stoppedAt = Date.now();
      run.kill("SIGTERM");
      await Promise.race([exited, new Promise((r) => setTimeout(r, 5000))]);
      assert.ok(Date.now() - stoppedAt < 5000, "check.sh took too long to stop");

      // The step is gone with it.
      await new Promise((r) => setTimeout(r, 200));
      assert.throws(() => process.kill(stepPid, 0), { code: "ESRCH" });

      // The next run gets slot 1 without waiting.
      const { plan, stderr } = await runPlan(ctx);
      assert.equal(plan.LOCK_SLOT, "1");
      assert.doesNotMatch(stderr, /Waiting/);
    } finally {
      if (run.exitCode === null && run.signalCode === null) {
        run.kill("SIGKILL");
        await exited;
      }
    }
  });
});

// Fake tools whose git reports these changes against the merge base.
async function withChanges(ctx, { changed = [], untracked = [], base = "abc123" }) {
  const calls = await withFakeTools(ctx);
  const log = join(ctx.dir, "calls.log");
  await writeFile(
    join(ctx.dir, "git"),
    `#!/bin/sh
echo "git $*" >> "${log}"
case "$*" in
  *merge-base*) ${base ? `echo ${base}` : "exit 1"} ;;
  *"diff --name-only"*) printf '%s' '${changed.map((file) => `${file}\n`).join("")}' ;;
  *"ls-files --others --exclude-standard") printf '%s' '${untracked.map((file) => `${file}\n`).join("")}' ;;
esac
exit 0
`,
    "utf8",
  );
  // The lane rules are the real ones; other scripts are only logged.
  await writeFile(
    join(ctx.dir, "node"),
    `#!/bin/sh
case "$1" in
  scripts/ci-changes.mjs) exec "${process.execPath}" "$@" ;;
esac
echo "node $*" >> "${log}"
`,
    "utf8",
  );
  return async () => (await calls()).filter((line) => !line.startsWith("git "));
}

const commands = (log) => log.map((line) => line.split(" ").slice(0, 2).join(" "));

test("--changed runs only the lanes the branch's changes need", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withChanges(ctx, { changed: ["crates/core/src/lib.rs"] });
    const result = await runCheck(ctx, ["--changed"]);
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    assert.deepEqual(commands(log), ["cargo fmt", "cargo clippy", "cargo test"]);
    assert.match(log[1], /-p mergetray-types -p mergetray-tools -p mergetray-protocols -p mergetray-core/);
    assert.match(result.stdout, /bindings are committed and current/);
  });
});

test("--changed counts untracked files and skips Rust for interface changes", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withChanges(ctx, { untracked: ["apps/desktop/src/new.ts"] });
    const result = await runCheck(ctx, ["--changed"]);
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    assert.ok(log.some((line) => line.startsWith("pnpm exec tsc")));
    assert.ok(!log.some((line) => line.startsWith("cargo")), log.join("\n"));
  });
});

test("--changed compiles the workspace once when both Rust lanes are needed", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withChanges(ctx, {
      changed: ["crates/core/src/lib.rs", "apps/desktop/src-tauri/src/main.rs"],
    });
    const result = await runCheck(ctx, ["--changed"]);
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    assert.deepEqual(commands(log), ["cargo fmt", "cargo clippy", "cargo test"]);
    assert.match(log[1], /--workspace/);
  });
});

test("--changed runs nothing for documentation, and everything without a base", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withChanges(ctx, { changed: ["README.md"] });
    const result = await runCheck(ctx, ["--changed"]);
    assert.equal(result.code, 0, result.stderr);
    assert.deepEqual(await calls(), []);
    assert.match(result.stdout, /No checks needed/);
  });
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withChanges(ctx, { base: "" });
    const result = await runCheck(ctx, ["--changed"]);
    assert.equal(result.code, 0, result.stderr);
    const log = await calls();
    for (const tool of ["cargo test --workspace", "pnpm exec vitest", "node scripts/build-website"]) {
      assert.ok(log.some((line) => line.startsWith(tool)), `${tool}\n${log.join("\n")}`);
    }
  });
});

test("--changed can't be combined with --lane", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const result = await runCheck(ctx, ["--changed", "--lane", "desktop"]);
    assert.equal(result.code, 2);
    assert.match(result.stderr, /Usage/);
  });
});

test("on CI, rust-core runs clippy beside the tests and still reports its failure", async () => {
  await withFakeSysctl(8, async (ctx) => {
    const calls = await withFakeTools(ctx);
    // Clippy finishes only once the tests have started.
    await writeFile(
      join(ctx.dir, "cargo"),
      `#!/bin/sh
echo "cargo $1 $CARGO_TARGET_DIR" >> "${join(ctx.dir, "calls.log")}"
case "$1" in
  test) : > "${join(ctx.dir, "testing")}" ;;
  clippy)
    i=0
    while [ ! -f "${join(ctx.dir, "testing")}" ]; do
      i=$((i + 1)); [ "$i" -lt 100 ] || exit 9
      sleep 0.05
    done
    echo "a lint fired"
    exit 1
    ;;
esac
exit 0
`,
      "utf8",
    );
    const result = await runCheck(ctx, ["--lane", "rust-core"], { os: "Linux", ci: true });
    assert.equal(result.code, 1);
    assert.match(result.stdout, /a lint fired/);
    assert.match(result.stderr, /Failed:.*\n  clippy \(rust-core/);
    const log = await calls();
    assert.ok(log.includes("cargo clippy target/clippy"), log.join("\n"));
  });
});

test("scales lock slots, lane mode, and job caps for low-RAM machines", async () => {
  // 16 GB detected via sysctl hw.memsize: single slot, sequential lanes, capped jobs.
  await withFakeSysctl(
    16,
    async (ctx) => {
      const { plan } = await runPlan(ctx);
      assert.equal(plan.MEMORY_GB, "16");
      assert.equal(plan.MAX_CONCURRENT, "1");
      assert.equal(plan.LANE_MODE, "sequential");
      assert.equal(plan.CARGO_BUILD_JOBS, "3");
      assert.equal(plan.JS_JOBS, "2");
      assert.equal(plan.RUST_TEST_THREADS, "3");

      // Single-lane runs also respect RAM job caps.
      const rustLane = await runPlan({ ...ctx, args: ["--lane", "rust"] });
      assert.equal(rustLane.plan.CARGO_BUILD_JOBS, "3");
      assert.equal(rustLane.plan.RUST_TEST_THREADS, "3");
      const desktopLane = await runPlan({ ...ctx, args: ["--lane", "desktop"] });
      assert.equal(desktopLane.plan.JS_JOBS, "2");
    },
    { memoryGb: 16 },
  );

  // 28 cores with CHECK_MEMORY_GB=16 still stays single-slot and sequential;
  // CI=1 remains unaffected by local RAM caps.
  await withFakeSysctl(28, async (ctx) => {
    const lowRam = await runPlan({ ...ctx, extraEnv: { CHECK_MEMORY_GB: "16" } });
    assert.equal(lowRam.plan.MEMORY_GB, "16");
    assert.equal(lowRam.plan.MAX_CONCURRENT, "1");
    assert.equal(lowRam.plan.LANE_MODE, "sequential");
    assert.equal(lowRam.plan.CARGO_BUILD_JOBS, "3");
    assert.equal(lowRam.plan.JS_JOBS, "2");
    assert.equal(lowRam.plan.RUST_TEST_THREADS, "3");

    const ciLowRam = await runPlan({
      ...ctx,
      extraEnv: { CI: "1", CHECK_MEMORY_GB: "16" },
    });
    assert.equal(ciLowRam.plan.LANE_MODE, "parallel");
    assert.equal(ciLowRam.plan.CARGO_BUILD_JOBS, "28");
    assert.equal(ciLowRam.plan.JS_JOBS, "14");
  });

  // Low-core 16 GB machine does not inflate jobs above its CPU budget.
  await withFakeSysctl(
    2,
    async (ctx) => {
      const { plan } = await runPlan(ctx);
      assert.equal(plan.BUDGET, "2");
      assert.equal(plan.CARGO_BUILD_JOBS, "2");
      assert.equal(plan.JS_JOBS, "2");
      assert.equal(plan.RUST_TEST_THREADS, "2");
    },
    { memoryGb: 16 },
  );

  // 24 GB scales conservatively: single slot regardless of cores, capped jobs, parallel lanes.
  await withFakeSysctl(
    16,
    async (ctx) => {
      const { plan } = await runPlan(ctx);
      assert.equal(plan.MEMORY_GB, "24");
      assert.equal(plan.MAX_CONCURRENT, "1");
      assert.equal(plan.LANE_MODE, "parallel");
      assert.equal(plan.CARGO_BUILD_JOBS, "4");
      assert.equal(plan.JS_JOBS, "2");
      assert.equal(plan.RUST_TEST_THREADS, "4");
    },
    { memoryGb: 24 },
  );

  // 32 GB caps default concurrency at 2 slots even on 28 cores.
  await withFakeSysctl(
    28,
    async (ctx) => {
      const { plan } = await runPlan(ctx);
      assert.equal(plan.MEMORY_GB, "32");
      assert.equal(plan.MAX_CONCURRENT, "2");
      assert.equal(plan.LANE_MODE, "parallel");
    },
    { memoryGb: 32 },
  );
});

test("detects Linux /proc/meminfo, honors low-RAM overrides, and validates CHECK_MEMORY_GB and CHECK_JS_JOBS", async () => {
  await withFakeSysctl(
    16,
    async (ctx) => {
      const meminfoPath = join(ctx.dir, "meminfo");
      // Realistic 16 GB Linux MemTotal (~15.51 GiB rounds to 16 GB).
      await writeFile(meminfoPath, "MemTotal:       16266840 kB\nMemFree:        123456 kB\n", "utf8");

      const linux = await runPlan({
        ...ctx,
        args: ["--lane", "rust-core"],
        extraEnv: {
          FAKE_UNAME: "Linux",
          _MERGETRAY_MEMINFO_FILE: meminfoPath,
        },
      });
      assert.equal(linux.plan.MEMORY_GB, "16");
      assert.equal(linux.plan.MAX_CONCURRENT, "1");
      assert.equal(linux.plan.CARGO_BUILD_JOBS, "3");
      assert.equal(linux.plan.JS_JOBS, "2");

      // Explicit overrides bypass low-RAM caps.
      const overridden = await runPlan({
        ...ctx,
        extraEnv: {
          CHECK_MAX_CONCURRENT: "2",
          CARGO_BUILD_JOBS: "6",
          CHECK_JS_JOBS: "4",
          RUST_TEST_THREADS: "5",
        },
      });
      assert.equal(overridden.plan.MAX_CONCURRENT, "2");
      assert.equal(overridden.plan.CARGO_BUILD_JOBS, "6");
      assert.equal(overridden.plan.JS_JOBS, "4");
      assert.equal(overridden.plan.RUST_TEST_THREADS, "5");

      // Invalid values fail fast with exit code 2.
      for (const [key, value] of [
        ["CHECK_MEMORY_GB", "0"],
        ["CHECK_MEMORY_GB", "nope"],
        ["CHECK_JS_JOBS", "0"],
        ["CHECK_JS_JOBS", "nope"],
      ]) {
        await assert.rejects(
          runPlan({ ...ctx, extraEnv: { [key]: value } }),
          (error) => error.code === 2 && new RegExp(key).test(error.stderr),
        );
      }
    },
    { memoryGb: 16 },
  );
});

test("runs Rust and JS lanes sequentially on <= 16 GB RAM and continues to JS if Rust fails", async () => {
  await withFakeSysctl(
    16,
    async (ctx) => {
      const calls = await withFakeTools(ctx);
      const rustDone = join(ctx.dir, "rust-done");
      await writeFile(
        join(ctx.dir, "cargo"),
        `#!/bin/sh
echo "cargo $*" >> "${join(ctx.dir, "calls.log")}"
if [ "$1" = "test" ]; then
  : > "${rustDone}"
fi
exit 0
`,
        "utf8",
      );
      // Fail loudly if the JS lane starts before the Rust lane finishes cargo test.
      await writeFile(
        join(ctx.dir, "node"),
        `#!/bin/sh
echo "node $*" >> "${join(ctx.dir, "calls.log")}"
if [ "$1" = "scripts/build-website.mjs" ] && [ ! -f "${rustDone}" ]; then
  echo "JS lane started before Rust lane finished" >&2
  exit 9
fi
exit 0
`,
        "utf8",
      );

      const result = await runCheck(ctx, []);
      assert.equal(result.code, 0, result.stderr);
      assert.match(result.stdout, /sequentially.*Rust: 3 jobs, JS: 2 workers/);
      assert.match(result.stdout, /bindings are committed and current/);
      assert.match(result.stdout, /third-party licenses are current/);

      const log = await calls();
      const rustTestIdx = log.findIndex((line) => line.startsWith("cargo test"));
      const websiteIdx = log.findIndex((line) => line.startsWith("node scripts/build-website.mjs"));
      const vitestIdx = log.findIndex((line) => line.startsWith("pnpm exec vitest"));
      assert.ok(rustTestIdx >= 0 && websiteIdx > rustTestIdx && vitestIdx > websiteIdx, log.join("\n"));
    },
    { memoryGb: 16 },
  );

  // If Rust fails in sequential mode, JS still runs so one run reports all failures.
  await withFakeSysctl(
    16,
    async (ctx) => {
      const calls = await withFakeTools(ctx);
      await writeFile(
        join(ctx.dir, "cargo"),
        `#!/bin/sh
echo "cargo $*" >> "${join(ctx.dir, "calls.log")}"
if [ "$1" = "clippy" ]; then exit 1; fi
exit 0
`,
        "utf8",
      );
      const result = await runCheck(ctx, []);
      assert.equal(result.code, 1);
      assert.match(result.stderr, /Failed:.*\n  clippy \(warnings are errors\)\n/);
      const log = await calls();
      assert.ok(log.some((line) => line.startsWith("pnpm exec vitest")), log.join("\n"));
      assert.doesNotMatch(result.stdout, /bindings are committed and current/);
      assert.doesNotMatch(result.stdout, /third-party licenses are current/);
    },
    { memoryGb: 16 },
  );
});
