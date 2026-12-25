/**
 * Typing a reply on as it's written. Agents send text in uneven bursts, or all
 * at once; it's shown a word at a time at a speed that follows what's left.
 */

export interface Typing {
  /** Characters shown so far. A fraction, so slow typing still adds up. */
  shown: number;
  /** Characters a second. */
  speed: number;
}

/** About how long it takes to catch up with what's been received. */
const CATCH_UP_MS = 420;
/** The slowest typing, in characters a second. */
const MIN_SPEED = 55;
/** How long the speed takes to change, so a burst doesn't show as a jump. */
const EASE_MS = 140;
/** The longest one frame counts for: a window back from hiding doesn't leap ahead. */
const MAX_FRAME_MS = 50;

/** Where typing has got to `ms` later, with `length` characters received. */
export function advance({ shown, speed }: Typing, length: number, ms: number): Typing {
  const elapsed = Math.min(ms, MAX_FRAME_MS);
  const wanted = Math.max(MIN_SPEED, ((length - shown) * 1000) / CATCH_UP_MS);
  const next = speed + (wanted - speed) * (1 - Math.exp(-elapsed / EASE_MS));
  const at = shown + (next * elapsed) / 1000;
  return at >= length ? { shown: length, speed: 0 } : { shown: at, speed: next };
}

/** Longer runs without a space, such as a path, don't wait for their end. */
const LONGEST_WORD = 32;
/** Where text can break: after a space, or after a character of a script that has none. */
const BREAK = /[\s\u3000-\u30ff\u3400-\u9fff\uac00-\ud7af\uff00-\uffef]/;

/** The first `shown` characters as Markdown that's fit to show, ending on a whole word. */
export function revealed(text: string, shown: number, finished: boolean): string {
  if (finished && shown >= text.length) return text;
  const limit = Math.min(Math.floor(shown), text.length);
  let end = limit;
  while (end > 0 && limit - end < LONGEST_WORD && !BREAK.test(text.charAt(end - 1))) {
    // The next character is a space, so the word before it is whole.
    if (end < text.length && /\s/.test(text.charAt(end))) break;
    end -= 1;
  }
  if (limit - end >= LONGEST_WORD) end = limit;
  // Don't split an emoji.
  if (/[\ud800-\udbff]/.test(text.charAt(end - 1))) end -= 1;
  return tidyTail(text.slice(0, end));
}

/**
 * Unfinished Markdown, made to look like what it's about to be: open emphasis
 * is closed, and marks that mean nothing yet are held back.
 */
export function tidyTail(text: string): string {
  const lines = text.trimEnd().split("\n");
  if (insideFence(lines)) {
    if (/^\s*[`~]{1,2}$/.test(lines.at(-1) ?? "")) lines.pop();
    return lines.join("\n");
  }
  const last = lines.at(-1) ?? "";
  const markerOnly =
    /^\s*(?:>\s*)*(?:[-*+]|\d+[.)]?|#{1,6}|>)?(?:\s+\[[ xX]?\]?)?$/.test(last) ||
    /^\s*(?:[-*_=]{1,}|`{3,}[^`]*|~{3,}.*)$/.test(last);
  if (last !== "" && markerOnly) return tidyTail(lines.slice(0, -1).join("\n"));
  if (/^\s*\|/.test(last)) return holdTable(lines);
  lines[lines.length - 1] = closeInline(last);
  return lines.join("\n").trimEnd();
}

function insideFence(lines: readonly string[]): boolean {
  let fence = "";
  lines.forEach((line, index) => {
    const mark = /^\s*(`{3,}|~{3,})(.*)$/.exec(line);
    const [, ticks = "", rest = ""] = mark ?? [];
    if (mark === null) return;
    if (fence === "") {
      // Its language may still be coming.
      if (index < lines.length - 1) fence = ticks;
    } else if (rest.trim() === "" && ticks.startsWith(fence)) fence = "";
  });
  return fence !== "";
}

/** A table shows once its header is known, then a row at a time. */
function holdTable(lines: string[]): string {
  let start = lines.length;
  while (start > 0 && /^\s*\|/.test(lines[start - 1] ?? "")) start -= 1;
  const rows = lines.length - start;
  const whole = /\|\s*$/.test(lines.at(-1) ?? "");
  const kept = rows <= 2 ? 0 : whole ? rows : rows - 1;
  return lines
    .slice(0, start + kept)
    .join("\n")
    .trimEnd();
}

const MARKS = ["**", "~~", "*", "_"] as const;

function closeInline(line: string): string {
  let text = line;
  // A link shows its words until its address is all there.
  text = text.replace(/!?\[([^\]]*)(?:\](?:\([^)]*)?)?$/, (match, words: string) =>
    /^!?\[[ xX]\]$/.test(match) ? match : words,
  );
  const open: string[] = [];
  for (let at = 0; at < text.length;) {
    if (open.at(-1) === "`") {
      if (text.charAt(at) === "`") open.pop();
      at += 1;
      continue;
    }
    if (text.charAt(at) === "\\") {
      at += 2;
      continue;
    }
    if (text.charAt(at) === "`") {
      open.push("`");
      at += 1;
      continue;
    }
    const mark = MARKS.find((candidate) => text.startsWith(candidate, at));
    if (mark === undefined) {
      at += 1;
      continue;
    }
    const before = text.charAt(at - 1);
    const after = text.charAt(at + mark.length);
    if (open.at(-1) === mark && before !== "" && !/\s/.test(before)) open.pop();
    else if (!/\s/.test(after) && !/\w/.test(before)) open.push(mark);
    at += mark.length;
  }
  let closed = text;
  for (const mark of open.reverse()) {
    closed = closed.trimEnd();
    // Nothing after it yet.
    closed = closed.endsWith(mark) ? closed.slice(0, -mark.length) : closed + mark;
  }
  return closed.trimEnd();
}
