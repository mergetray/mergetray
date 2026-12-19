import { memo, useMemo, useState } from "react";
// eslint-disable-next-line @typescript-eslint/no-restricted-imports -- Mermaid renders locally.
import { useQuery } from "@tanstack/react-query";
import hljs from "highlight.js/lib/common";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";

function MermaidCodeBlock({ text }: { text: string }) {
  const [showSource, setShowSource] = useState(false);
  const diagram = useQuery({
    queryKey: ["mermaid", text],
    queryFn: async () => {
      const { renderDiagram } = await import("../lib/diagram");
      return renderDiagram(text);
    },
    staleTime: Infinity,
    retry: false,
  });
  return (
    <div className="prose-code-block">
      <div className="prose-code-actions">
        <span className="prose-code-language">mermaid</span>
        <Button
          variant="ghost"
          size="micro"
          onClick={() => {
            setShowSource(!showSource);
          }}
        >
          {showSource ? "Diagram" : "Source"}
        </Button>
        <CopyButton text={text} what="code" />
      </div>
      {!showSource && diagram.data ? (
        <div className="prose-diagram">
          <img src={diagram.data} alt="Mermaid diagram" />
        </div>
      ) : (
        <>
          {!showSource && (
            <p className="prose-code-status" role="status">
              {diagram.error
                ? `Could not render diagram: ${diagram.error.message}`
                : "Rendering diagram…"}
            </p>
          )}
          <pre className="prose-code">
            <code>{text}</code>
          </pre>
        </>
      )}
    </div>
  );
}

/** Fenced code keeps its exact source, including when shown as a diagram. */
export const CodeBlock = memo(function CodeBlock({
  text,
  language,
  streaming = false,
}: {
  text: string;
  language: string;
  streaming?: boolean;
}) {
  const highlighted = useMemo(
    () =>
      !streaming && language !== "mermaid" && hljs.getLanguage(language)
        ? hljs.highlight(text, { language, ignoreIllegals: true }).value
        : null,
    [streaming, language, text],
  );
  if (language === "mermaid" && !streaming) {
    return <MermaidCodeBlock text={text} />;
  }
  return (
    <div className="prose-code-block">
      <div className="prose-code-actions">
        <span className="prose-code-language">{language || "text"}</span>
        <CopyButton text={text} what="code" />
      </div>
      <pre className="prose-code">
        {highlighted === null ? (
          <code>{text}</code>
        ) : (
          // highlight.js escapes source text and adds only its own token markup.
          <code dangerouslySetInnerHTML={{ __html: highlighted }} />
        )}
      </pre>
    </div>
  );
});
