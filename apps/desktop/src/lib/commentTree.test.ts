import { describe, expect, it } from "vitest";

import type { ContextComment } from "../bindings/ContextComment";
import { commentTree, type CommentNode } from "./commentTree";

const comment = (id: string, parentId: string | null): ContextComment => ({
  id,
  threadId: "a",
  parentId,
  actor: "human",
  sessionId: null,
  revision: 1,
  body: id,
  createdAt: 0,
  editedAt: null,
  deletedAt: null,
  reactions: [],
});

/** The tree as nested ids, for comparing. */
const shape = (node: CommentNode): unknown => [node.comment.id, node.children.map(shape)];

describe("commentTree", () => {
  it("keeps a reply whose parent is missing under the first comment", () => {
    const root = commentTree([comment("a", null), comment("c", "gone")]);
    expect(root && shape(root)).toEqual(["a", [["c", []]]]);
  });
});
