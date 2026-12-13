import type { MatchCondition } from "../bindings/MatchCondition";
import type { MatchRule } from "../bindings/MatchRule";

export function conditionsOf(rule: MatchRule | null): MatchCondition[] {
  return rule === null ? [] : "all" in rule ? rule.all : [{ kind: "equals", ...rule }];
}

export function describeCondition(condition: MatchCondition): string {
  switch (condition.kind) {
    case "equals":
      return `${condition.path} is "${condition.equals}"`;
    case "item_added":
      return `"${condition.value}" added in ${condition.path}, previously ${condition.previousPath}`;
  }
}
