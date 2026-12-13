import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { CodeBlock } from "./CodeBlock";

vi.mock("../api", () => ({ apiErrorOf: vi.fn() }));
vi.mock("../lib/diagram", () => ({
  renderDiagram: vi.fn().mockResolvedValue("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="),
}));

function render(text: string, language: string) {
  return renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <CodeBlock text={text} language={language} />
    </QueryClientProvider>,
  );
}

describe("CodeBlock", () => {
  it("highlights language aliases while escaping source markup", () => {
    const html = render('const value = "<script>alert(1)</script>";', "js");
    expect(html).toContain('class="hljs-keyword"');
    expect(html).toContain("&lt;script&gt;");
    expect(html).not.toContain("<script>");
  });
});
