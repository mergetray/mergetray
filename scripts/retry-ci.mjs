// Automatically retries a completed CI run when a GitHub-hosted macOS job was
// cancelled before running any steps due to a runner acquisition timeout.
//
// Reads configuration from environment variables when invoked directly:
//   GH_TOKEN / GITHUB_TOKEN  token with actions:write and checks:read
//   GITHUB_REPOSITORY        owner/repo
//   WORKFLOW_RUN_ID          completed workflow run ID
//   WORKFLOW_RUN_ATTEMPT     (optional) expected run attempt from the trigger event
//   MAX_RETRIES              (optional) retry cap, defaults to 2 (at most 3 attempts)
import { pathToFileURL } from "node:url";

const GITHUB_API_ORIGIN = "https://api.github.com";
const GATE_JOB_NAMES = new Set(["check"]);
const RUNNER_ACQUISITION_TIMEOUT_PATTERNS = [
  /not acquired by runner of type hosted/i,
  /not started within the maximum wait time/i,
];

export const DEFAULT_MAX_RETRIES = 2;

function githubHeaders(token) {
  return {
    Authorization: `Bearer ${token}`,
    Accept: "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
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

export function isMacosRunnerJob(job) {
  return (
    Array.isArray(job.labels) &&
    job.labels.some(
      (label) => typeof label === "string" && /^macos-/i.test(label),
    )
  );
}

export function cancelledBeforeRunningSteps(job) {
  const noSteps = !Array.isArray(job.steps) || job.steps.length === 0;
  const noRunner = !job.runner_id && !job.runner_name;
  return (
    job.status === "completed" &&
    job.conclusion === "cancelled" &&
    noSteps &&
    noRunner
  );
}

export function hasRunnerAcquisitionTimeoutAnnotation(annotations) {
  return (
    Array.isArray(annotations) &&
    annotations.some(
      (annotation) =>
        typeof annotation?.message === "string" &&
        RUNNER_ACQUISITION_TIMEOUT_PATTERNS.some((pattern) =>
          pattern.test(annotation.message),
        ),
    )
  );
}

export function isSupersededRun(run, recentRuns) {
  if (run.event !== "pull_request" && run.event !== "push") return false;
  if (!Array.isArray(recentRuns)) return false;
  const headRepoId = run.head_repository?.id ?? null;
  return recentRuns.some(
    (other) =>
      other.id !== run.id &&
      other.event === run.event &&
      other.head_branch === run.head_branch &&
      (headRepoId === null || other.head_repository?.id === headRepoId) &&
      other.run_number > run.run_number,
  );
}

export function evaluateRetry({
  run,
  jobs,
  annotationsByJobId,
  recentRuns = [],
  maxRetries = DEFAULT_MAX_RETRIES,
}) {
  if (run.status !== "completed") {
    return {
      shouldRetry: false,
      mode: null,
      timedOutJobs: [],
      reason: `Run ${run.id} is not completed (status: ${run.status}).`,
    };
  }

  if (run.conclusion !== "failure" && run.conclusion !== "cancelled") {
    return {
      shouldRetry: false,
      mode: null,
      timedOutJobs: [],
      reason: `Run ${run.id} concluded with ${run.conclusion}; nothing to retry.`,
    };
  }

  if (
    !Number.isInteger(run.run_attempt) ||
    run.run_attempt < 1 ||
    run.run_attempt > maxRetries
  ) {
    return {
      shouldRetry: false,
      mode: null,
      timedOutJobs: [],
      reason: `Retry cap reached for run ${run.id} (attempt ${run.run_attempt}, max retries ${maxRetries}).`,
    };
  }

  if (isSupersededRun(run, recentRuns)) {
    return {
      shouldRetry: false,
      mode: null,
      timedOutJobs: [],
      reason: `A newer run already exists for ${run.head_branch}; skipping retry of run ${run.id}.`,
    };
  }

  const timedOutJobs = [];
  const timedOutJobIds = new Set();
  for (const job of jobs) {
    if (
      isMacosRunnerJob(job) &&
      cancelledBeforeRunningSteps(job) &&
      hasRunnerAcquisitionTimeoutAnnotation(annotationsByJobId.get(job.id))
    ) {
      timedOutJobs.push(job);
      timedOutJobIds.add(job.id);
    }
  }

  if (timedOutJobs.length === 0) {
    return {
      shouldRetry: false,
      mode: null,
      timedOutJobs: [],
      reason: `No macOS job in run ${run.id} was cancelled before running steps due to a hosted runner acquisition timeout.`,
    };
  }

  for (const job of jobs) {
    if (timedOutJobIds.has(job.id)) continue;
    if (job.conclusion === "success" || job.conclusion === "skipped") continue;
    if (GATE_JOB_NAMES.has(job.name) && job.conclusion === "failure") continue;
    return {
      shouldRetry: false,
      mode: null,
      timedOutJobs: [],
      reason: `Job "${job.name}" ended with "${job.conclusion}"; skipping automatic retry.`,
    };
  }

  const mode = timedOutJobs.length === 1 ? "rerun-job" : "rerun-run";

  const jobNames = timedOutJobs.map((job) => job.name).join(", ");
  return {
    shouldRetry: true,
    mode,
    timedOutJobs,
    reason: `Retrying run ${run.id} (attempt ${run.run_attempt}/${maxRetries + 1}) via ${mode} after macOS runner acquisition timeout in: ${jobNames}.`,
  };
}

async function fetchJson(fetchImpl, url, headers) {
  const response = await fetchImpl(url, { headers });
  if (!response.ok) {
    const detail = (await response.text()).trim();
    throw new Error(
      `GitHub API GET ${url} failed (${response.status})${detail ? `: ${detail}` : ""}`,
    );
  }
  return { data: await response.json(), headers: response.headers };
}

async function fetchPaginated(fetchImpl, startUrl, headers, extractItems) {
  const items = [];
  let url = startUrl;
  while (url) {
    const { data, headers: responseHeaders } = await fetchJson(
      fetchImpl,
      url,
      headers,
    );
    items.push(...extractItems(data));
    url = nextPageUrl(responseHeaders.get("link"));
  }
  return items;
}

export async function retryWorkflowRun({
  repository,
  runId,
  expectedAttempt = null,
  token,
  maxRetries = DEFAULT_MAX_RETRIES,
  fetchImpl = fetch,
}) {
  const headers = githubHeaders(token);
  const base = `${GITHUB_API_ORIGIN}/repos/${repository}`;

  const { data: run } = await fetchJson(
    fetchImpl,
    `${base}/actions/runs/${runId}`,
    headers,
  );

  if (
    run.status !== "completed" ||
    (expectedAttempt !== null && run.run_attempt !== expectedAttempt)
  ) {
    return {
      retried: false,
      mode: null,
      reason: `Run ${runId} was already retried or is no longer completed (status: ${run.status}, attempt: ${run.run_attempt}).`,
    };
  }

  if (
    (run.conclusion !== "failure" && run.conclusion !== "cancelled") ||
    run.run_attempt > maxRetries
  ) {
    const decision = evaluateRetry({
      run,
      jobs: [],
      annotationsByJobId: new Map(),
      maxRetries,
    });
    return { retried: false, mode: null, reason: decision.reason };
  }

  const jobs = await fetchPaginated(
    fetchImpl,
    `${base}/actions/runs/${runId}/attempts/${run.run_attempt}/jobs?per_page=100`,
    headers,
    (page) => page.jobs ?? [],
  );

  const candidates = jobs.filter(
    (job) => isMacosRunnerJob(job) && cancelledBeforeRunningSteps(job),
  );

  const annotationsByJobId = new Map();
  for (const job of candidates) {
    const annotations = await fetchPaginated(
      fetchImpl,
      `${base}/check-runs/${job.id}/annotations?per_page=100`,
      headers,
      (page) => (Array.isArray(page) ? page : []),
    );
    annotationsByJobId.set(job.id, annotations);
  }

  let recentRuns = [];
  const hasTimedOutCandidate = candidates.some((job) =>
    hasRunnerAcquisitionTimeoutAnnotation(annotationsByJobId.get(job.id)),
  );
  if (
    hasTimedOutCandidate &&
    (run.event === "pull_request" || run.event === "push") &&
    run.workflow_id &&
    run.head_branch
  ) {
    const query = new URLSearchParams({
      event: run.event,
      branch: run.head_branch,
      per_page: "20",
    });
    const { data } = await fetchJson(
      fetchImpl,
      `${base}/actions/workflows/${run.workflow_id}/runs?${query}`,
      headers,
    );
    recentRuns = data.workflow_runs ?? [];
  }

  const decision = evaluateRetry({
    run,
    jobs,
    annotationsByJobId,
    recentRuns,
    maxRetries,
  });

  if (!decision.shouldRetry) {
    return { retried: false, mode: null, reason: decision.reason };
  }

  const rerunUrl =
    decision.mode === "rerun-job"
      ? `${base}/actions/jobs/${decision.timedOutJobs[0].id}/rerun`
      : `${base}/actions/runs/${runId}/rerun`;

  const response = await fetchImpl(rerunUrl, { method: "POST", headers });
  if (!response.ok) {
    const detail = (await response.text()).trim();
    throw new Error(
      `GitHub API POST ${rerunUrl} failed (${response.status})${detail ? `: ${detail}` : ""}`,
    );
  }

  return { retried: true, mode: decision.mode, reason: decision.reason };
}

function parsePositiveInt(value, name) {
  if (!/^[1-9]\d*$/.test(String(value ?? ""))) {
    throw new Error(`${name} must be a positive integer (got: ${value})`);
  }
  return Number.parseInt(value, 10);
}

async function main() {
  const token = process.env.GH_TOKEN || process.env.GITHUB_TOKEN;
  const repository = process.env.GITHUB_REPOSITORY;
  if (!token) throw new Error("GH_TOKEN or GITHUB_TOKEN is required.");
  if (!repository || !/^[^/]+\/[^/]+$/.test(repository)) {
    throw new Error(`Invalid GITHUB_REPOSITORY: ${repository}`);
  }
  const runId = parsePositiveInt(
    process.env.WORKFLOW_RUN_ID,
    "WORKFLOW_RUN_ID",
  );
  const expectedAttempt = process.env.WORKFLOW_RUN_ATTEMPT
    ? parsePositiveInt(process.env.WORKFLOW_RUN_ATTEMPT, "WORKFLOW_RUN_ATTEMPT")
    : null;
  const maxRetries = process.env.MAX_RETRIES
    ? parsePositiveInt(process.env.MAX_RETRIES, "MAX_RETRIES")
    : DEFAULT_MAX_RETRIES;

  const result = await retryWorkflowRun({
    repository,
    runId,
    expectedAttempt,
    token,
    maxRetries,
  });
  process.stdout.write(`${result.reason}\n`);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(1);
  });
}
