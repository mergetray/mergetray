import { expect, it } from "vitest";

import { parseMarkdown } from "./markdown";
import {
  joinStreamMentions,
  splitStreamMentions,
  streamLinkId,
  withStreamMention,
} from "./streamMention";

const ID = "0f8e6f8c-3c1e-4a49-9d4b-1c2f3e4d5a6b";
const OTHER = "a1b2c3d4-e5f6-4789-8abc-def012345678";

it("puts a stream at the start of a message as a link carrying its id", () => {
  expect(withStreamMention("", { id: ID, title: "Fix login" })).toBe(
    `[Fix login](mergetray://stream/${ID}) `,
  );
  expect(withStreamMention("what's left?", { id: ID, title: "Fix login" })).toBe(
    `[Fix login](mergetray://stream/${ID}) what's left?`,
  );
});

it("adds a second stream after the first, and doesn't repeat one already there", () => {
  const one = withStreamMention("why?", { id: ID, title: "Fix login" });
  const two = withStreamMention(one, { id: OTHER, title: "Docs" });
  expect(two).toBe(
    `[Fix login](mergetray://stream/${ID}) [Docs](mergetray://stream/${OTHER}) why?`,
  );
  expect(withStreamMention(two, { id: ID, title: "Fix login" })).toBe(two);
});

it("splits the leading streams from what was typed, and joins them back unchanged", () => {
  const text = `[Fix login](mergetray://stream/${ID}) [Docs](mergetray://stream/${OTHER}) why?`;
  const split = splitStreamMentions(text);
  expect(split).toEqual({
    mentions: [
      { id: ID, title: "Fix login" },
      { id: OTHER, title: "Docs" },
    ],
    rest: "why?",
  });
  expect(joinStreamMentions(split.mentions, split.rest)).toBe(text);
  expect(joinStreamMentions([], "plain")).toBe("plain");
});

it("leaves a message without a leading stream alone", () => {
  const text = `see [Fix login](mergetray://stream/${ID})`;
  expect(splitStreamMentions(text)).toEqual({ mentions: [], rest: text });
  expect(splitStreamMentions("")).toEqual({ mentions: [], rest: "" });
});

it("escapes brackets in a stream's name so the link survives, as Markdown reads it", () => {
  const text = withStreamMention("", { id: ID, title: "Fix [auth] \\ bug\nnow" });
  expect(splitStreamMentions(text).mentions).toEqual([{ id: ID, title: "Fix [auth] \\ bug now" }]);
  const [block] = parseMarkdown(`${text}why?`);
  const parts = block?.kind === "paragraph" ? block.parts : [];
  expect(parts[0]).toEqual({
    kind: "link",
    text: "Fix [auth] \\ bug now",
    href: `mergetray://stream/${ID}`,
    external: false,
  });
});

it("reads a stream's id from its link", () => {
  expect(streamLinkId(`mergetray://stream/${ID}`)).toBe(ID);
  expect(streamLinkId("mergetray://stream/nope")).toBeNull();
  expect(streamLinkId(`https://example.com/${ID}`)).toBeNull();
});
