import { test } from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_MAX_RETRIES,
  evaluateRetry,
  retryWorkflowRun,
} from "./retry-ci.mjs";

const ACQUISITION_TIMEOUT_ANNOTATIONS = [
  {
    annotation_level: "failure",
    message:
      "The job was not acquired by Runner of type hosted even after multiple attempts",
  },
  {
    annotation_level: "notice",
    message:
      "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.",
  },
];

function makeRun(overrides = {}) {
  return {
    id: 49843922240,
    workflow_id: 123456,
    run_number: 50,
    run_attempt: 1,
    status: "completed",
    conclusion: "failure",
    event: "pull_request",
    head_branch: "mergetray/my-stream",
    head_repository: { id: 9001 },
    ...overrides,
  };
}

function makeJob(overrides = {}) {
  return {
    id: 1,
    name: "changes",
    status: "completed",
    conclusion: "success",
    labels: ["ubuntu-26.04"],
    runner_id: 1000000515,
    runner_name: "GitHub Actions 1000000515",
    steps: [{ name: "Set up job", status: "completed", conclusion: "success" }],
    ...overrides,
  };
}

function makeTimedOutMacosJob(overrides = {}) {
  return makeJob({
    id: 200,
    name: "rust",
    conclusion: "cancelled",
    labels: ["macos-15"],
    runner_id: 0,
    runner_name: "",
    steps: [],
    ...overrides,
  });
}

function makeStandardJobs(rustOverrides = {}, extraJobs = []) {
  return [
    makeJob({ id: 100, name: "changes" }),
    makeJob({ id: 101, name: "rustfmt" }),
    makeTimedOutMacosJob(rustOverrides),
    makeJob({
      id: 102,
      name: "desktop",
      conclusion: "skipped",
      runner_id: null,
      runner_name: null,
      steps: [],
    }),
    makeJob({
      id: 103,
      name: "website",
      conclusion: "skipped",
      runner_id: null,
      runner_name: null,
      steps: [],
    }),
    makeJob({
      id: 104,
      name: "licenses",
      conclusion: "skipped",
      runner_id: null,
      runner_name: null,
      steps: [],
    }),
    makeJob({ id: 300, name: "check", conclusion: "failure" }),
    ...extraJobs,
  ];
}

test("retries a CI run when the macOS rust job was cancelled before running any steps due to runner acquisition timeout", () => {
  const decision = evaluateRetry({
    run: makeRun({ run_attempt: 1 }),
    jobs: makeStandardJobs(),
    annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
  });

  assert.equal(DEFAULT_MAX_RETRIES, 2);
  assert.equal(decision.shouldRetry, true);
  assert.equal(decision.mode, "rerun-job");
  assert.deepEqual(
    decision.timedOutJobs.map((job) => job.id),
    [200],
  );
});

test("caps retries at maxRetries (default 2: retries attempts 1 and 2, stops on attempt 3)", () => {
  const jobs = makeStandardJobs();
  const annotationsByJobId = new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]);

  const attempt2 = evaluateRetry({
    run: makeRun({ run_attempt: 2 }),
    jobs,
    annotationsByJobId,
  });
  assert.equal(attempt2.shouldRetry, true);

  const attempt3 = evaluateRetry({
    run: makeRun({ run_attempt: 3 }),
    jobs,
    annotationsByJobId,
  });
  assert.equal(attempt3.shouldRetry, false);
  assert.match(attempt3.reason, /cap/i);

  const customCap = evaluateRetry({
    run: makeRun({ run_attempt: 2 }),
    jobs,
    annotationsByJobId,
    maxRetries: 1,
  });
  assert.equal(customCap.shouldRetry, false);
  assert.match(customCap.reason, /cap/i);
});

test("does not retry when the macOS job ran steps before failing or being cancelled", () => {
  const failedJob = makeTimedOutMacosJob({
    conclusion: "failure",
    runner_id: 1000000547,
    runner_name: "GitHub Actions 1000000547",
    steps: [{ name: "Check", status: "completed", conclusion: "failure" }],
  });
  assert.equal(
    evaluateRetry({
      run: makeRun(),
      jobs: makeStandardJobs(failedJob),
      annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
    }).shouldRetry,
    false,
  );

  const cancelledMidRun = makeTimedOutMacosJob({
    conclusion: "cancelled",
    runner_id: 1000000353,
    runner_name: "GitHub Actions 1000000353",
    steps: [{ name: "Set up job", status: "completed", conclusion: "success" }],
  });
  assert.equal(
    evaluateRetry({
      run: makeRun(),
      jobs: makeStandardJobs(cancelledMidRun),
      annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
    }).shouldRetry,
    false,
  );
});

test("does not retry concurrency or manual cancellations without a runner acquisition timeout annotation", () => {
  const concurrency = evaluateRetry({
    run: makeRun({ conclusion: "cancelled" }),
    jobs: makeStandardJobs(),
    annotationsByJobId: new Map([
      [
        200,
        [
          {
            annotation_level: "failure",
            message:
              "Canceling since a higher priority waiting request for CI-refs/pull/32/merge exists",
          },
        ],
      ],
    ]),
  });
  assert.equal(concurrency.shouldRetry, false);

  const manual = evaluateRetry({
    run: makeRun({ conclusion: "cancelled" }),
    jobs: makeStandardJobs(),
    annotationsByJobId: new Map([[200, []]]),
  });
  assert.equal(manual.shouldRetry, false);
});

test("does not retry non-macOS runner acquisition timeouts", () => {
  const decision = evaluateRetry({
    run: makeRun(),
    jobs: makeStandardJobs({ name: "desktop", labels: ["ubuntu-26.04"] }),
    annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
  });
  assert.equal(decision.shouldRetry, false);
});

test("does not retry when another non-gate lane also failed", () => {
  const jobs = makeStandardJobs().map((job) =>
    job.name === "desktop"
      ? makeJob({ id: 102, name: "desktop", conclusion: "failure" })
      : job,
  );
  const decision = evaluateRetry({
    run: makeRun(),
    jobs,
    annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
  });
  assert.equal(decision.shouldRetry, false);
  assert.match(decision.reason, /desktop/);
});

test("does not retry when a newer run already exists for the same branch and repository", () => {
  const run = makeRun({ id: 10, run_number: 50 });
  const newerSameRepo = makeRun({ id: 11, run_number: 51 });
  const newerDifferentFork = makeRun({
    id: 12,
    run_number: 52,
    head_repository: { id: 9999 },
  });

  const superseded = evaluateRetry({
    run,
    jobs: makeStandardJobs(),
    annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
    recentRuns: [run, newerSameRepo],
  });
  assert.equal(superseded.shouldRetry, false);
  assert.match(superseded.reason, /newer run/i);

  const differentFork = evaluateRetry({
    run,
    jobs: makeStandardJobs(),
    annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
    recentRuns: [run, newerDifferentFork],
  });
  assert.equal(differentFork.shouldRetry, true);
});

test("uses rerun-job mode when the run concluded as cancelled with no failed gate job", () => {
  const jobs = makeStandardJobs().map((job) =>
    job.name === "check"
      ? makeJob({
          id: 300,
          name: "check",
          conclusion: "skipped",
          runner_id: null,
          runner_name: null,
          steps: [],
        })
      : job,
  );
  const decision = evaluateRetry({
    run: makeRun({ conclusion: "cancelled" }),
    jobs,
    annotationsByJobId: new Map([[200, ACQUISITION_TIMEOUT_ANNOTATIONS]]),
  });
  assert.equal(decision.shouldRetry, true);
  assert.equal(decision.mode, "rerun-job");
});

test("uses rerun-run mode when multiple macOS jobs timed out acquiring a runner", () => {
  const secondTimedOut = makeTimedOutMacosJob({
    id: 201,
    name: "rust-extra",
  });
  const decision = evaluateRetry({
    run: makeRun({ run_attempt: 1 }),
    jobs: makeStandardJobs({}, [secondTimedOut]),
    annotationsByJobId: new Map([
      [200, ACQUISITION_TIMEOUT_ANNOTATIONS],
      [201, ACQUISITION_TIMEOUT_ANNOTATIONS],
    ]),
  });
  assert.equal(decision.shouldRetry, true);
  assert.equal(decision.mode, "rerun-run");
  assert.deepEqual(
    decision.timedOutJobs.map((job) => job.id),
    [200, 201],
  );
});

test("retryWorkflowRun queries GitHub APIs, avoids unnecessary annotation calls, and posts rerun-job", async () => {
  const requests = [];
  const run = makeRun({ id: 777, run_attempt: 1 });
  const jobs = makeStandardJobs();

  const fakeFetch = async (url, init = {}) => {
    const method = init.method ?? "GET";
    requests.push(`${method} ${url}`);
    if (method === "GET" && url === "https://api.github.com/repos/mergetray/mergetray/actions/runs/777") {
      return new Response(JSON.stringify(run), { status: 200 });
    }
    if (
      method === "GET" &&
      url ===
        "https://api.github.com/repos/mergetray/mergetray/actions/runs/777/attempts/1/jobs?per_page=100"
    ) {
      return new Response(JSON.stringify({ jobs }), { status: 200 });
    }
    if (
      method === "GET" &&
      url ===
        "https://api.github.com/repos/mergetray/mergetray/check-runs/200/annotations?per_page=100"
    ) {
      return new Response(JSON.stringify(ACQUISITION_TIMEOUT_ANNOTATIONS), {
        status: 200,
      });
    }
    if (
      method === "GET" &&
      url.startsWith(
        "https://api.github.com/repos/mergetray/mergetray/actions/workflows/123456/runs?",
      )
    ) {
      return new Response(JSON.stringify({ workflow_runs: [run] }), {
        status: 200,
      });
    }
    if (
      method === "POST" &&
      url ===
        "https://api.github.com/repos/mergetray/mergetray/actions/jobs/200/rerun"
    ) {
      return new Response(null, { status: 201 });
    }
    throw new Error(`Unexpected request: ${method} ${url}`);
  };

  const result = await retryWorkflowRun({
    repository: "mergetray/mergetray",
    runId: 777,
    expectedAttempt: 1,
    token: "test-token",
    fetchImpl: fakeFetch,
  });

  assert.equal(result.retried, true);
  assert.equal(result.mode, "rerun-job");
  // Only the cancelled zero-step macOS job (id 200) should have its annotations fetched.
  assert.equal(
    requests.filter((entry) => entry.includes("/annotations")).length,
    1,
  );
  assert.ok(
    requests.includes(
      "POST https://api.github.com/repos/mergetray/mergetray/actions/jobs/200/rerun",
    ),
  );
});

test("retryWorkflowRun skips cleanly when the run was already retried manually", async () => {
  const requests = [];
  const fakeFetch = async (url, init = {}) => {
    const method = init.method ?? "GET";
    requests.push(`${method} ${url}`);
    if (method === "GET" && url.endsWith("/actions/runs/777")) {
      return new Response(
        JSON.stringify(makeRun({ id: 777, run_attempt: 2, status: "in_progress" })),
        { status: 200 },
      );
    }
    throw new Error(`Unexpected request: ${method} ${url}`);
  };

  const result = await retryWorkflowRun({
    repository: "mergetray/mergetray",
    runId: 777,
    expectedAttempt: 1,
    token: "test-token",
    fetchImpl: fakeFetch,
  });

  assert.equal(result.retried, false);
  assert.match(result.reason, /already/i);
  assert.equal(requests.length, 1);
});
