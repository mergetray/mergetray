import type { LinkedSource } from "../bindings/LinkedSource";

/** The facts every kind of source has, for showing one without caring which it is. */
export interface SourceFacts {
  /** "GitHub issue" or "Linear issue". */
  kindLabel: string;
  /** Where the facts come from, for "Fetched from …". */
  tracker: "GitHub" | "Linear";
  /** Short reference, such as `acme/widgets#12` or `ENG-123`. */
  reference: string;
  title: string;
  body: string;
  /** The state as shown: "open", "closed", or a Linear state like "In Progress". */
  state: string;
  /** Extra context after the state, such as the Linear team and assignee. */
  context: string[];
  author: string | null;
  labels: string[];
  url: string;
  fetchedAt: number;
}

export function sourceFacts(source: LinkedSource): SourceFacts {
  switch (source.kind) {
    case "github_issue": {
      const { issue, snapshot } = source;
      return {
        kindLabel: "GitHub issue",
        tracker: "GitHub",
        reference: `${issue.repo.owner}/${issue.repo.name}#${String(issue.number)}`,
        title: snapshot.title,
        body: snapshot.body,
        state: snapshot.state.toLowerCase(),
        context: [],
        author: snapshot.author,
        labels: snapshot.labels,
        url: snapshot.url,
        fetchedAt: snapshot.fetchedAt,
      };
    }
    case "linear_issue": {
      const { issue, snapshot } = source;
      return {
        kindLabel: "Linear issue",
        tracker: "Linear",
        reference: issue.identifier,
        title: snapshot.title,
        body: snapshot.description,
        state: snapshot.state,
        context: [
          snapshot.team,
          ...(snapshot.assignee === null ? [] : [`assigned to ${snapshot.assignee}`]),
        ],
        author: snapshot.creator,
        labels: snapshot.labels,
        url: snapshot.url,
        fetchedAt: snapshot.fetchedAt,
      };
    }
  }
}
