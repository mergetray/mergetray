// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { StreamDeviceProvider } from "../api/queries";
import { ImageSession, parseSessionFileLink, Prose } from "./Prose";

describe("Prose", () => {
  it("shows a stream named in a message as a chip, not a file link", () => {
    const id = "0f8e6f8c-3c1e-4a49-9d4b-1c2f3e4d5a6b";
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <ImageSession value="session-1">
          <Prose text={`[Fix login](mergetray://stream/${id}) what's left?`} />
        </ImageSession>
      </QueryClientProvider>,
    );

    expect(html).toContain('class="prose-stream"');
    expect(html).toContain(">Fix login</span>");
    expect(html).not.toContain("<button");
    expect(html).not.toContain("Show in Finder");
  });

  it("offers an external image as a link without embedding it", () => {
    const url = "https://example.test/screenshot.png";
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <Prose text={`![Screenshot](${url})`} />
      </QueryClientProvider>,
    );

    expect(html).not.toContain("<img");
    expect(html).toContain(`href="${url}"`);
    expect(html).toContain("Screenshot");
  });

  it("renders non-external file links as plain text outside a session", () => {
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <Prose text="[Host](/etc/passwd) [FileUrl](file:///System/Applications/Calculator.app) [Rel](src/app.ts)" />
      </QueryClientProvider>,
    );

    expect(html).not.toContain("<button");
    expect(html).not.toContain("Show in Finder");
    expect(html).toContain("Host");
    expect(html).toContain("FileUrl");
    expect(html).toContain("Rel");
  });

  it("renders safe session file links as buttons and refuses unsupported schemes", () => {
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <ImageSession value="session-1">
          <Prose text="[Good](src/app.ts:42) [BadScheme](smb://evil.test/share)" />
        </ImageSession>
      </QueryClientProvider>,
    );

    expect(html).toContain("<button");
    expect(html).toContain("Good");
    expect(html).toContain("BadScheme");
    expect(html).not.toContain("smb://evil.test/share");
  });

  it("renders session file links as plain text on remote devices", () => {
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <StreamDeviceProvider deviceId="device-remote">
          <ImageSession value="session-1">
            <Prose text="[Good](src/app.ts:42)" />
          </ImageSession>
        </StreamDeviceProvider>
      </QueryClientProvider>,
    );

    expect(html).not.toContain("<button");
    expect(html).not.toContain("Show in Finder");
    expect(html).toContain("Good");
  });

  it("parses local file links and rejects remote hosts, schemes, and malformed escapes", () => {
    expect(parseSessionFileLink("src/app.ts:42:5")).toBe("src/app.ts");
    expect(parseSessionFileLink("src/app.ts#L10-L20")).toBe("src/app.ts");
    expect(parseSessionFileLink("file:///tmp/my%20file.ts#L3")).toBe("/tmp/my file.ts");
    expect(parseSessionFileLink("file://localhost/tmp/a.ts")).toBe("/tmp/a.ts");
    expect(parseSessionFileLink("file://evil.example/etc/passwd")).toBeNull();
    expect(parseSessionFileLink("smb://evil.example/share")).toBeNull();
    expect(parseSessionFileLink("javascript:alert(1)")).toBeNull();
    expect(parseSessionFileLink("%E0%A4%A")).toBeNull();
  });

  it("highlights closed code blocks while deferring unclosed blocks during streaming", () => {
    const markdown = ["```js", "const done = 1;", "```", "", "```js", "const inProgress = 2;"].join(
      "\n",
    );
    const html = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <Prose text={markdown} streaming />
      </QueryClientProvider>,
    );
    const codeBlocks = html.match(/<pre class="prose-code">[\s\S]*?<\/pre>/g) ?? [];
    expect(codeBlocks).toHaveLength(2);
    expect(codeBlocks[0]).toContain('class="hljs-keyword"');
    expect(codeBlocks[1]).not.toContain('class="hljs-keyword"');
    expect(codeBlocks[1]).toContain("const inProgress = 2;");
  });
});
