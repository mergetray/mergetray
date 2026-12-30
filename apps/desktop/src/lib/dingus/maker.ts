/** What the skin maker asks the agent for, beyond the person's own words. */

/** The longest description or change the core accepts (`crates/core/src/dingus_skins.rs`). */
export const MAX_CHANGE_CHARS = 10_000;
/** Enough of one problem to fix it; a skin's error message can be any length. */
const MAX_PROBLEM_CHARS = 1_000;

const clip = (text: string, most: number) => {
  const chars = Array.from(text);
  return chars.length <= most ? text : `${chars.slice(0, most - 1).join("")}…`;
};

/** Asks the agent to fix what testing found, within what the core takes as a change. */
export function fixRequest(problems: readonly string[]): string {
  const lines = problems.map((problem) => `\n- ${clip(problem, MAX_PROBLEM_CHARS)}`).join("");
  return clip(`Fix these problems found while testing it:${lines}`, MAX_CHANGE_CHARS);
}

/** What to ask the agent for: a new skin, or a revision of `previous`. */
export interface SkinRequest {
  description: string;
  previous: string | null;
  feedback: string | null;
}

/** A version of a skin as written and tried out. */
export interface MadeSkin {
  source: string;
  /** What's wrong with it; empty when it works. */
  problems: string[];
  /** Its picture, once it works. */
  picture: string | null;
  /** What it couldn't do of what the person asked, and why. */
  leftOut: string[];
  /** Whether it was fixed automatically after a first version failed. */
  retried: boolean;
}

export type MakeStage = "writing" | "checking" | "fixing";

interface Writer {
  generate: (
    request: SkinRequest,
  ) => Promise<{ source: string; problems: string[]; leftOut: string[] }>;
  check: (source: string) => Promise<{ problems: string[]; picture: string | null }>;
  onStage?: (stage: MakeStage) => void;
}

const describeError = (error: unknown) => (error instanceof Error ? error.message : String(error));

/**
 * Writes a skin and tries it out. A version that fails goes back to the agent
 * once, with what was found, so most failures never reach the person.
 */
export async function makeSkin(
  request: SkinRequest,
  { generate, check, onStage }: Writer,
): Promise<MadeSkin> {
  const attempt = async (asked: SkinRequest, stage: MakeStage) => {
    onStage?.(stage);
    const draft = await generate(asked);
    // The core's own findings mean it can't start; no need to try it.
    if (draft.problems.length > 0) return { ...draft, picture: null };
    onStage?.("checking");
    const tried = await check(draft.source).catch((error: unknown) => ({
      problems: [describeError(error)],
      picture: null,
    }));
    return { ...draft, ...tried };
  };

  const first = await attempt(request, "writing");
  if (first.problems.length === 0) return { ...first, retried: false };
  try {
    const fixed = await attempt(
      {
        description: request.description,
        previous: first.source,
        feedback: fixRequest(first.problems),
      },
      "fixing",
    );
    return { ...fixed, retried: true };
  } catch (error) {
    return {
      ...first,
      problems: [...first.problems, `Fixing it automatically didn't work: ${describeError(error)}`],
      retried: true,
    };
  }
}
