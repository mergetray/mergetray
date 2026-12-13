/** A thread's comments as the tree their replies make. */
import type { ContextComment } from "../bindings/ContextComment";

export interface CommentNode {
  comment: ContextComment;
  /** Replies to this comment, oldest first. */
  children: CommentNode[];
  /** Every reply below this comment, at any depth. */
  replies: number;
}

/**
 * The thread's first comment, with each reply under the comment it answers.
 * `comments` come oldest first, so a reply follows what it answers. A reply
 * whose parent isn't there goes under the first comment, so nothing is lost.
 */
export function commentTree(comments: readonly ContextComment[]): CommentNode | null {
  const [first, ...rest] = comments;
  if (first === undefined) return null;
  const root: CommentNode = { comment: first, children: [], replies: 0 };
  const nodes = new Map<string, CommentNode>([[first.id, root]]);
  for (const comment of rest) {
    const node: CommentNode = { comment, children: [], replies: 0 };
    nodes.set(comment.id, node);
    (nodes.get(comment.parentId ?? first.id) ?? root).children.push(node);
  }
  const count = (node: CommentNode): number => {
    node.replies = node.children.reduce((sum, child) => sum + 1 + count(child), 0);
    return node.replies;
  };
  count(root);
  return root;
}
