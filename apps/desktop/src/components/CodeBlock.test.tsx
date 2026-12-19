// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { CodeBlock } from "./CodeBlock";
import { renderDiagram } from "../lib/diagram";

vi.mock("../api", () => ({ apiErrorOf: vi.fn() }));
vi.mock("../lib/diagram", () => ({
  renderDiagram: vi.fn().mockResolvedValue("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="),
}));

function render(text: string, language: string, streaming = false) {
  return renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <CodeBlock text={text} language={language} streaming={streaming} />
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

  it("defers syntax highlighting while a code block is still streaming", () => {
    const html = render('const value = "<script>alert(1)</script>";', "js", true);
    expect(html).not.toContain('class="hljs-keyword"');
    expect(html).toContain("&lt;script&gt;");
    expect(html).not.toContain("<script>");
  });

  it("defers mermaid rendering and query caching while a diagram is still streaming", async () => {
    vi.mocked(renderDiagram).mockClear();
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const client = new QueryClient();
    const host = document.createElement("div");
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(
          <QueryClientProvider client={client}>
            <CodeBlock text="graph TD; A-->" language="mermaid" streaming />
          </QueryClientProvider>,
        );
        await new Promise((resolve) => setTimeout(resolve, 0));
      });
      expect(renderDiagram).not.toHaveBeenCalled();
      expect(client.getQueryCache().findAll({ queryKey: ["mermaid"] })).toHaveLength(0);
      expect(host.textContent).not.toContain("Rendering diagram");

      await act(async () => {
        root.render(
          <QueryClientProvider client={client}>
            <CodeBlock text="graph TD; A-->B" language="mermaid" streaming={false} />
          </QueryClientProvider>,
        );
        await new Promise((resolve) => setTimeout(resolve, 0));
      });
      expect(renderDiagram).toHaveBeenCalledTimes(1);
    } finally {
      act(() => {
        root.unmount();
      });
      client.clear();
      vi.unstubAllGlobals();
    }
  });
});
