/**
 * An agent's drafted title and description, typed out once they arrive: the
 * title first, then the body. Long text types faster, so the whole thing stays
 * brief and you're never left waiting on the animation.
 */

interface Message {
  title: string;
  body: string;
}

const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });

/** The characters as a reader sees them, so an emoji never shows half-typed. */
const graphemes = (text: string) => Array.from(segmenter.segment(text), (part) => part.segment);

const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

const titleDuration = (title: string) => clamp(graphemes(title).length * 16, 180, 450);
const bodyDuration = (body: string) => clamp(graphemes(body).length * 5, 0, 1700);

/** How long, in milliseconds, typing out the whole message takes. */
function typeOutDuration({ title, body }: Message): number {
  return titleDuration(title) + bodyDuration(body);
}

/** What of the message shows `elapsed` milliseconds into typing it out. */
export function typeOut(message: Message, elapsed: number): Message & { done: boolean } {
  if (elapsed >= typeOutDuration(message)) return { ...message, done: true };
  const prefix = (text: string, progress: number) => {
    const chars = graphemes(text);
    return chars.slice(0, Math.floor(chars.length * clamp(progress, 0, 1))).join("");
  };
  const forTitle = titleDuration(message.title);
  if (elapsed < forTitle) {
    return { title: prefix(message.title, elapsed / forTitle), body: "", done: false };
  }
  return {
    title: message.title,
    body: prefix(message.body, (elapsed - forTitle) / bodyDuration(message.body)),
    done: false,
  };
}
