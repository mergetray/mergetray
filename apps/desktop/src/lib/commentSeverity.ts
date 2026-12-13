import type { CommentSeverity } from "../bindings/CommentSeverity";

export const COMMENT_SEVERITY: Record<CommentSeverity, string> = {
  blocking: "Blocking",
  suggestion: "Suggestion",
  nit: "Nit",
};
