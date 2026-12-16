// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { ReviewThreadsEntry } from "./ReviewThreadsEntry";

it("preserves quoted HTML and hides only the trailing review identity", () => {
  const body = "Preserve `<!-- sentry -->`\n\n~~~html\n<div>expected</div>\n~~~";
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <ReviewThreadsEntry
        number={969}
        at={0}
        threads={[
          {
            id: null,
            resolved: false,
            outdated: false,
            path: "app.ts",
            line: 1,
            side: null,
            author: "reviewer",
            body: `${body}\n\n<!-- mergetray-review-comment:01a1c7b0-9ade-7312-85af-412f775fb664 -->`,
            url: null,
            createdAt: "2026-11-10T00:00:00Z",
            comments: 1,
            threadComments: [],
            commentsComplete: true,
            reviewId: null,
            diffHunk: "",
          },
        ]}
      />
    </QueryClientProvider>,
  );
  const host = document.createElement("div");
  host.innerHTML = markup;
  expect([...host.querySelectorAll("code")].map((code) => code.textContent)).toEqual([
    "<!-- sentry -->",
    "<div>expected</div>",
  ]);
  expect(host.textContent).not.toContain("mergetray-review-comment");
});
