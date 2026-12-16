import { test } from "node:test";
import assert from "node:assert/strict";
import { evaluateRetry } from "./retry-ci.mjs";

const TIMEOUT_ANNOTATION = [
  {
    annotation_level: "failure",
    message:
      "The job was not acquired by Runner of type hosted even after multiple attempts",
  },
];

function makeRun(overrides = {}) {
  return {
    id: 100,
    workflow_id: 1,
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

function makeTimedOutMacosJob(overrides = {}) {
  return {
    id: 200,
    name: "rust-desktop",
    status: "completed",
    conclusion: "cancelled",
    labels: ["macos-15"],
    runner_id: 0,
    runner_name: "",
    steps: [],
    ...overrides,
  };
}

test("retries a zero-step cancelled macOS runner acquisition timeout up to the retry cap", () => {
  const jobs = [
    makeTimedOutMacosJob(),
    { id: 300, name: "check", status: "completed", conclusion: "failure", labels: ["ubuntu-26.04"], steps: [] },
  ];
  const annotationsByJobId = new Map([[200, TIMEOUT_ANNOTATION]]);

  const attempt1 = evaluateRetry({ run: makeRun({ run_attempt: 1 }), jobs, annotationsByJobId });
  assert.equal(attempt1.shouldRetry, true);
  assert.equal(attempt1.mode, "rerun-job");

  const attempt3 = evaluateRetry({ run: makeRun({ run_attempt: 3 }), jobs, annotationsByJobId });
  assert.equal(attempt3.shouldRetry, false);
});

test("does not retry real failures, non-timeout cancellations, or superseded runs", () => {
  const annotationsByJobId = new Map([[200, TIMEOUT_ANNOTATION]]);

  // Ran steps before failing
  assert.equal(
    evaluateRetry({
      run: makeRun(),
      jobs: [makeTimedOutMacosJob({ conclusion: "failure", runner_id: 1, steps: [{ name: "Check" }] })],
      annotationsByJobId,
    }).shouldRetry,
    false,
  );

  // Cancelled without a runner acquisition timeout annotation (manual or concurrency cancel)
  assert.equal(
    evaluateRetry({
      run: makeRun({ conclusion: "cancelled" }),
      jobs: [makeTimedOutMacosJob()],
      annotationsByJobId: new Map([[200, []]]),
    }).shouldRetry,
    false,
  );

  // Superseded by a newer run on the same branch
  assert.equal(
    evaluateRetry({
      run: makeRun({ id: 10, run_number: 50 }),
      jobs: [makeTimedOutMacosJob()],
      annotationsByJobId,
      recentRuns: [makeRun({ id: 11, run_number: 51 })],
    }).shouldRetry,
    false,
  );
});
