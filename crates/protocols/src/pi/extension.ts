/**
 * MergeTray's extension for Pi, loaded with `pi --mode rpc -e <this file>`.
 * MergeTray writes this file to its data folder before each launch; edit it
 * here, in `crates/core/src/pi/extension.ts`.
 *
 * 1. MergeTray's tools. RPC mode has no flag for a per-session MCP server
 *    (earendil-works/pi#11067), so MergeTray passes the path to a private
 *    config file in `MERGETRAY_PI_MCP_FILE`: one `mcpServers` entry
 *    (`command`, `args`, `env`), the same server Claude Code gets through
 *    `--mcp-config`. It is registered as `mergetray` with direct exposure, so
 *    the model sees its tools like built-in ones.
 *
 * 2. Approvals. Pi has no permission system, so this extension asks MergeTray
 *    before `edit` and `write` outside the working folder and, when enabled,
 *    before shell commands. Automatic steps allow local edits and MergeTray
 *    tools and decline other actions directly.
 *    Calls made by other tools (codemode scripts) pass through here as well.
 *
 *    The question uses Pi's extension UI subprotocol. `ctx.ui.confirm` writes
 *    to stdout:
 *
 *      {"type":"extension_ui_request","id":"<uuid>","method":"confirm",
 *       "title":"mergetray:approval",
 *       "message":"{\"toolCallId\":\"…\",\"toolName\":\"bash\",\"input\":{…}}"}
 *
 *    `message` is JSON text naming the tool call. MergeTray shows it as an
 *    approval request and answers on stdin once the person decides:
 *
 *      {"type":"extension_ui_response","id":"<uuid>","confirmed":true}
 *
 *    `confirmed: false` (or `cancelled: true`) blocks the call with the
 *    DECLINED reason. Pi then ends the call as an error result with no
 *    `durationMs`, which MergeTray records as declined. The question has no
 *    timeout: it waits for the person, or for MergeTray to stop Pi.
 *
 * 3. Sandboxed commands. Automatic steps can't use Pi's `bash`, which nothing
 *    confines. When MergeTray passes a sandbox in `MERGETRAY_PI_SANDBOX` (a
 *    JSON array: the program and arguments that run one shell command in it,
 *    followed by its timeout in seconds and the command), the `mergetray_run`
 *    tool runs each command that way instead. The sandbox stops everything a
 *    command started once it ends; this extension also stops the command's
 *    process group, and asks the sandbox to clean up when it stops a command.
 *    Sandboxed commands can't make or move links, so one running alongside a
 *    file tool can't change the path this extension checked.
 */
import { Type } from "@earendil-works/pi-ai";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { spawn } from "node:child_process";
import { lstatSync, readFileSync, realpathSync } from "node:fs";
import { dirname, isAbsolute, relative, resolve } from "node:path";

/** The `confirm` title MergeTray recognizes as its approval request. */
const APPROVAL = "mergetray:approval";
/** What the model reads when the person declines. */
const DECLINED = "MergeTray: the person declined this request.";
/** How long a sandboxed command may run by default, in seconds. */
const RUN_TIMEOUT = 600;
/** How much of a command's output the model gets back: the end, where errors are. */
const RUN_OUTPUT = 50_000;
/** How long a stopped command's sandbox gets to clean up, in milliseconds. */
const RUN_STOP_GRACE = 2_000;

/** The sandbox prefix MergeTray passed, if it passed one. */
function sandboxPrefix(): string[] | undefined {
  const value = process.env.MERGETRAY_PI_SANDBOX;
  if (!value) return undefined;
  const prefix: unknown = JSON.parse(value);
  const strings = Array.isArray(prefix)
    ? prefix.filter((arg): arg is string => typeof arg === "string")
    : [];
  if (!Array.isArray(prefix) || strings.length === 0 || strings.length !== prefix.length) {
    throw new Error("MERGETRAY_PI_SANDBOX must be a non-empty array of strings.");
  }
  return strings;
}

/** Runs one shell command through the sandbox prefix, from the working folder. */
function runSandboxed(
  prefix: string[],
  command: string,
  cwd: string,
  timeout: number,
  signal: AbortSignal | undefined,
): Promise<{ text: string; exitCode: number | null }> {
  const [program = "", ...args] = prefix;
  return new Promise((resolve) => {
    let output = "";
    let timedOut = false;
    const child = spawn(program, [...args, String(timeout), command], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
      detached: true,
    });
    // The command's whole process group, so nothing it started keeps running.
    const signalGroup = (name: "SIGTERM" | "SIGKILL") => {
      try {
        if (child.pid !== undefined) process.kill(-child.pid, name);
      } catch {
        // The group is gone: everything in it has ended.
      }
    };
    const kill = () => {
      signalGroup("SIGKILL");
    };
    // SIGTERM first: the sandbox's shell then stops everything in the sandbox,
    // including processes that left the group. SIGKILL if it doesn't end.
    let killer: ReturnType<typeof setTimeout> | undefined;
    const stop = () => {
      signalGroup("SIGTERM");
      killer ??= setTimeout(kill, RUN_STOP_GRACE);
    };
    const timer = setTimeout(() => {
      timedOut = true;
      stop();
    }, timeout * 1000);
    signal?.addEventListener("abort", stop, { once: true });
    // It has its own process group, so it would outlive Pi being stopped.
    process.once("exit", kill);
    const collect = (chunk: Buffer) => {
      output = (output + chunk.toString("utf8")).slice(-RUN_OUTPUT);
    };
    child.stdout.on("data", collect);
    child.stderr.on("data", collect);
    const finish = (status: string, exitCode: number | null) => {
      clearTimeout(timer);
      clearTimeout(killer);
      signal?.removeEventListener("abort", stop);
      process.removeListener("exit", kill);
      // Whatever the command left in its group, with its output redirected,
      // stops with it.
      kill();
      const separator = output.endsWith("\n") || output === "" ? "" : "\n";
      resolve({ text: `${output}${separator}${status}`, exitCode });
    };
    child.on("error", (error) => {
      finish(`Couldn't start the command: ${error.message}`, null);
    });
    child.on("close", (code, killed) => {
      if (timedOut) finish(`The command timed out after ${String(timeout)} seconds.`, code);
      else if (signal?.aborted) finish("The command was stopped.", code);
      else if (code === null) finish(`Ended by ${String(killed)}`, null);
      else finish(`Exit code ${String(code)}`, code);
    });
  });
}

function outside(cwd: string, path: unknown): boolean {
  if (typeof path !== "string" || path === "") return true;
  const inside = relative(cwd, resolve(cwd, path));
  return inside === ".." || inside.startsWith("../") || isAbsolute(inside);
}

// Walk up from a new file to catch symlinked parent directories as well.
function worktreeWrite(cwd: string, path: unknown): boolean {
  if (typeof path !== "string" || path === "") {
    return false;
  }
  // Pi normalizes Unicode spaces before passing the path to the filesystem.
  const normalized = path.replace(/[\u00A0\u2000-\u200A\u202F\u205F\u3000]/g, " ");
  if (
    /^(~|@|file:\/\/)/i.test(normalized.trimStart()) ||
    normalized.split(/[/\\]/).includes("..")
  ) {
    return false;
  }
  try {
    const root = realpathSync(cwd);
    let target = resolve(root, normalized);
    if (
      target === root ||
      outside(root, target) ||
      relative(root, target).toLowerCase().split("/").includes(".git")
    ) {
      return false;
    }
    while (target !== root) {
      const entry = lstatSync(target, { throwIfNoEntry: false });
      if (entry?.isSymbolicLink() || (entry?.isFile() && entry.nlink > 1)) return false;
      target = dirname(target);
    }
    return target === root;
  } catch {
    return false;
  }
}

// Walk up from a read/search target to catch symlinked parent directories and hardlinks.
function worktreeRead(cwd: string, path: unknown, allowRoot: boolean): boolean {
  if (path === undefined) {
    return allowRoot;
  }
  if (typeof path !== "string" || path === "") {
    return false;
  }
  // Pi normalizes Unicode spaces before passing the path to the filesystem.
  const normalized = path.replace(/[\u00A0\u2000-\u200A\u202F\u205F\u3000]/g, " ");
  if (
    /^(~|@|file:\/\/)/i.test(normalized.trimStart()) ||
    normalized.split(/[/\\]/).includes("..")
  ) {
    return false;
  }
  try {
    const root = realpathSync(cwd);
    let target = resolve(root, normalized);
    if (target === root) {
      return allowRoot;
    }
    if (
      outside(root, target) ||
      relative(root, target).toLowerCase().split("/").includes(".git")
    ) {
      return false;
    }
    while (target !== root) {
      const entry = lstatSync(target, { throwIfNoEntry: false });
      if (entry?.isSymbolicLink() || (entry?.isFile() && entry.nlink > 1)) return false;
      target = dirname(target);
    }
    return target === root;
  } catch {
    return false;
  }
}

const MAX_GLOB_BRACE_DEPTH = 4;
const MAX_GLOB_BRACE_EXPANSIONS = 64;

type GlobAtom =
  | { kind: "literal"; ch: string }
  | { kind: "anyChar" }
  | { kind: "anySeq" }
  | { kind: "charClass"; negated: boolean; ranges: Array<[string, string]>; any: boolean };

function normalizeUnicodeSpaces(text: string): string {
  return text.replace(/[\u00A0\u2000-\u200A\u202F\u205F\u3000]/g, " ");
}

function findBraceGroup(
  pattern: string,
): { open: number; close: number; alternatives: string[] } | null | "invalid" {
  let inClass = false;
  let classStart = false;
  let open = -1;
  let braceDepth = 0;
  let altStart = 0;
  const alternatives: string[] = [];

  for (let i = 0; i < pattern.length; i++) {
    const ch = pattern[i];
    if (inClass) {
      if (classStart && (ch === "!" || ch === "^")) {
        classStart = false;
        continue;
      }
      if (ch === "]" && !classStart) {
        inClass = false;
      }
      classStart = false;
      continue;
    }
    if (ch === "[") {
      inClass = true;
      classStart = true;
    } else if (ch === "{") {
      if (braceDepth === 0) {
        open = i;
        altStart = i + 1;
      }
      braceDepth++;
    } else if (ch === "," && braceDepth === 1) {
      alternatives.push(pattern.slice(altStart, i));
      altStart = i + 1;
    } else if (ch === "}") {
      if (braceDepth === 0) return "invalid";
      braceDepth--;
      if (braceDepth === 0) {
        alternatives.push(pattern.slice(altStart, i));
        return { open, close: i, alternatives };
      }
    }
  }
  return braceDepth === 0 ? null : "invalid";
}

function expandGlobBraces(pattern: string, depth: number): string[] | null {
  if (depth > MAX_GLOB_BRACE_DEPTH) return null;
  const group = findBraceGroup(pattern);
  if (group === "invalid") return null;
  if (group === null) return [pattern];

  const inner = pattern.slice(group.open + 1, group.close);
  if (inner.includes("..")) return null;

  const prefix = pattern.slice(0, group.open);
  const suffix = pattern.slice(group.close + 1);
  const suffixes = expandGlobBraces(suffix, depth + 1);
  if (suffixes === null) return null;

  const expanded: string[] = [];
  for (const alt of group.alternatives) {
    const innerExpanded = expandGlobBraces(alt, depth + 1);
    if (innerExpanded === null) return null;
    for (const part of innerExpanded) {
      for (const tail of suffixes) {
        if (expanded.length >= MAX_GLOB_BRACE_EXPANSIONS) return null;
        expanded.push(`${prefix}${part}${tail}`);
      }
    }
  }
  return expanded;
}

function parseSegmentAtoms(segment: string): GlobAtom[] | null {
  const atoms: GlobAtom[] = [];
  for (let i = 0; i < segment.length; i++) {
    const ch = segment[i];
    if (ch === "?") {
      atoms.push({ kind: "anyChar" });
    } else if (ch === "*") {
      if (atoms[atoms.length - 1]?.kind !== "anySeq") {
        atoms.push({ kind: "anySeq" });
      }
    } else if (ch === "]") {
      return null;
    } else if (ch === "[") {
      i++;
      let negated = false;
      if (i < segment.length && (segment[i] === "!" || segment[i] === "^")) {
        negated = true;
        i++;
      }
      const ranges: Array<[string, string]> = [];
      let any = false;
      let sawItem = false;
      let closed = false;
      while (i < segment.length) {
        const cur = segment[i];
        if (cur === "]") {
          closed = true;
          break;
        }
        if (cur === "[" && segment[i + 1] === ":") {
          const endPosix = segment.indexOf(":]", i + 2);
          if (endPosix === -1) return null;
          i = endPosix + 2;
          any = true;
          sawItem = true;
          continue;
        }
        if (segment[i + 1] === "-") {
          if (segment[i + 2] === "]") {
            ranges.push([cur, cur], ["-", "-"]);
            i += 2;
          } else if (i + 2 < segment.length) {
            const end = segment[i + 2];
            if (cur > end) return null;
            ranges.push([cur, end]);
            i += 3;
          } else {
            return null;
          }
        } else {
          ranges.push([cur, cur]);
          i++;
        }
        sawItem = true;
      }
      if (!closed || !sawItem) return null;
      atoms.push({ kind: "charClass", negated, ranges, any });
    } else {
      atoms.push({ kind: "literal", ch: ch.toLowerCase() });
    }
  }
  return atoms;
}

function atomMatches(atom: GlobAtom, targetLower: string): boolean {
  switch (atom.kind) {
    case "literal":
      return atom.ch === targetLower;
    case "anyChar":
      return true;
    case "anySeq":
      return false;
    case "charClass": {
      if (atom.any) return true;
      const targetUpper = targetLower.toUpperCase();
      const matchesChar = (ch: string) =>
        atom.ranges.some(([lo, hi]) => ch >= lo && ch <= hi) !== atom.negated;
      return matchesChar(targetLower) || matchesChar(targetUpper);
    }
  }
}

function segmentMatchesFrom(atoms: GlobAtom[], ai: number, target: string, ti: number): boolean {
  if (ai >= atoms.length) return ti === target.length;
  const atom = atoms[ai];
  if (atom.kind === "anySeq") {
    if (segmentMatchesFrom(atoms, ai + 1, target, ti)) return true;
    if (ai === 0 && ti === 0 && target[0] === ".") return false;
    return ti < target.length && segmentMatchesFrom(atoms, ai, target, ti + 1);
  }
  if (ti >= target.length) return false;
  return atomMatches(atom, target[ti]) && segmentMatchesFrom(atoms, ai + 1, target, ti + 1);
}

function staticGlobPrefix(pattern: string): string {
  const parts: string[] = [];
  for (const segment of pattern.split("/")) {
    if (segment === "" || segment === ".") continue;
    if (/[*?[]/.test(segment)) break;
    parts.push(segment);
  }
  return parts.join("/");
}

function staticPrefixAllowed(cwd: string, searchPath: unknown, prefix: string): boolean {
  if (prefix === "") return true;
  if (typeof searchPath === "string" && searchPath !== "") {
    const normalizedBase = normalizeUnicodeSpaces(searchPath);
    try {
      const root = realpathSync(cwd);
      const baseResolved = resolve(root, normalizedBase);
      const baseEntry = lstatSync(baseResolved, { throwIfNoEntry: false });
      if (!baseEntry?.isFile()) {
        return worktreeRead(cwd, `${normalizedBase}/${prefix}`, true);
      }
    } catch {
      return false;
    }
  }
  return worktreeRead(cwd, prefix, true);
}

function worktreeGlobPatternAllowed(
  cwd: string,
  searchPath: unknown,
  pattern: unknown,
  allowNegation: boolean,
): boolean {
  if (typeof pattern !== "string" || pattern.includes("\0") || pattern.includes("\\")) {
    return false;
  }
  const normalized = normalizeUnicodeSpaces(pattern);
  if (/[?*+@!]\(/.test(normalized)) {
    return false;
  }
  const candidate = allowNegation && normalized.startsWith("!") ? normalized.slice(1) : normalized;
  if (candidate.trim() === "") {
    return false;
  }
  const expanded = expandGlobBraces(candidate, 0);
  if (expanded === null) return false;

  for (const item of expanded) {
    const trimmed = item.trimStart();
    if (trimmed === "" || /^(\/|~|@|file:\/\/)/i.test(trimmed)) {
      return false;
    }
    for (const segment of item.split("/")) {
      const atoms = parseSegmentAtoms(segment);
      if (atoms === null) return false;
      if (segmentMatchesFrom(atoms, 0, "..", 0) || segmentMatchesFrom(atoms, 0, ".git", 0)) {
        return false;
      }
    }
    if (!staticPrefixAllowed(cwd, searchPath, staticGlobPrefix(item))) {
      return false;
    }
  }
  return true;
}

function asks(toolName: string, input: Record<string, unknown>, cwd: string): boolean {
  switch (toolName) {
    case "bash":
      return process.env.MERGETRAY_PI_ASK_COMMANDS === "1";
    case "edit":
    case "write":
      return !worktreeWrite(cwd, input.path);
    default:
      return false;
  }
}

export default function mergetray(pi: ExtensionAPI) {
  const configFile = process.env.MERGETRAY_PI_MCP_FILE;
  if (configFile) {
    pi.registerMcpServer("mergetray", {
      ...JSON.parse(readFileSync(configFile, "utf8")),
      exposure: "direct",
      description: "MergeTray: the stream this session works on",
    });
  }

  pi.registerTool({
    name: "mergetray_ask_user",
    label: "Ask the user",
    description: "Ask the user a clarifying question and wait for their answer.",
    parameters: Type.Object({
      question: Type.String(),
      options: Type.Optional(Type.Array(Type.String(), { minItems: 1 })),
    }),
    async execute(_id, { question, options }, signal, _update, ctx) {
      const answer = options
        ? await ctx.ui.select(question, options, { signal })
        : await ctx.ui.input(question, undefined, { signal });
      return {
        content: [{ type: "text", text: answer ?? "The question was cancelled." }],
        details: {},
      };
    },
  });

  const sandbox = process.env.MERGETRAY_PI_WORKTREE_ONLY === "1" ? sandboxPrefix() : undefined;
  if (sandbox) {
    pi.registerTool({
      name: "mergetray_run",
      label: "Run a command",
      // Pi runs a message's tools together otherwise, so a check could read
      // files an edit beside it was still changing.
      executionMode: "sequential",
      description:
        "Run a shell command from the worktree, in MergeTray's sandbox: it can write only " +
        "inside the worktree (not .git) and $TMPDIR, can't use the network, and can read " +
        "only this project, the system, and installed toolchains. Use it for builds, tests, formatters, and linters. " +
        "Returns the end of the combined output and the exit code.",
      parameters: Type.Object({
        command: Type.String(),
        timeout: Type.Optional(
          Type.Number({
            description: `Seconds before it is stopped (default ${RUN_TIMEOUT}).`,
          }),
        ),
      }),
      async execute(_id, { command, timeout }, signal, _update, ctx) {
        const { text, exitCode } = await runSandboxed(
          sandbox,
          command,
          ctx.cwd,
          timeout ?? RUN_TIMEOUT,
          signal,
        );
        return { content: [{ type: "text", text }], details: { exitCode } };
      },
    });
  }

  pi.on("tool_call", async (event, ctx) => {
    const input = event.input as Record<string, unknown>;
    if (process.env.MERGETRAY_PI_WORKTREE_ONLY === "1") {
      // `mergetray_run` is registered only with a sandbox to run in.
      if (event.toolName === "mergetray_run" && sandbox !== undefined) return undefined;
      const allowed =
        event.toolName === "edit" || event.toolName === "write"
          ? worktreeWrite(ctx.cwd, input.path)
          : event.toolName === "read"
            ? worktreeRead(ctx.cwd, input.path, false)
            : event.toolName === "ls"
              ? worktreeRead(ctx.cwd, input.path, true)
              : event.toolName === "find"
                ? worktreeRead(ctx.cwd, input.path, true) &&
                  (input.pattern === undefined ||
                    worktreeGlobPatternAllowed(ctx.cwd, input.path, input.pattern, false))
                : event.toolName === "grep"
                  ? worktreeRead(ctx.cwd, input.path, true) &&
                    (input.glob === undefined ||
                      worktreeGlobPatternAllowed(ctx.cwd, input.path, input.glob, true))
                  : event.toolName.startsWith("mcp__mergetray__");
      return allowed ? undefined : { block: true, reason: "Tool unavailable in this automatic step." };
    }
    if (!asks(event.toolName, input, ctx.cwd)) return undefined;
    const allowed = await ctx.ui.confirm(
      APPROVAL,
      JSON.stringify({ toolCallId: event.toolCallId, toolName: event.toolName, input }),
    );
    return allowed ? undefined : { block: true, reason: DECLINED };
  });
}
