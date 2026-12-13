/**
 * Task boxes (`- [ ]`, `- [x]`) in Markdown, found in the source text so one
 * can be ticked without rewriting the rest. They're found in the order
 * `parseMarkdown` shows them; callers check the counts agree before using an
 * index, since this reads lines rather than parsing blocks.
 */

const QUOTE = /^[ \t]*> ?/;
const FENCE = /^[ \t]*(`{3,}(?!`)(?=[^`]*$)|~{3,})/;
const TASK = /^([ \t]*(?:[-*+]|\d{1,9}[.)]) +\[)[ xX]\](?: |$)/;

/** The offset of each task box's mark (the space or `x` inside it). */
export function taskBoxes(text: string): number[] {
  const boxes: number[] = [];
  let fence = "";
  let start = 0;
  for (const line of text.split("\n")) {
    const lineStart = start;
    start += line.length + 1;
    let rest = line.replace(/\r$/, "");
    let offset = lineStart;
    for (let quote = QUOTE.exec(rest); quote; quote = QUOTE.exec(rest)) {
      offset += quote[0].length;
      rest = rest.slice(quote[0].length);
    }
    if (fence !== "") {
      const trimmed = rest.trim();
      if (trimmed.length >= fence.length && trimmed === fence.charAt(0).repeat(trimmed.length))
        fence = "";
      continue;
    }
    const opened = FENCE.exec(rest);
    if (opened) {
      fence = opened[1] ?? "";
      continue;
    }
    const task = TASK.exec(rest);
    if (task) boxes.push(offset + (task[1] ?? "").length);
  }
  return boxes;
}

/** `text` with its `index`th task box set to `checked`; null if there's no
 * such box, or it's already set that way. */
export function setTask(text: string, index: number, checked: boolean): string | null {
  const at = taskBoxes(text)[index];
  if (at === undefined || (text.charAt(at) !== " ") === checked) return null;
  return `${text.slice(0, at)}${checked ? "x" : " "}${text.slice(at + 1)}`;
}
