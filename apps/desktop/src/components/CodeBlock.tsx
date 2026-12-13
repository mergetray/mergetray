import { memo, useMemo, useState } from "react";
// eslint-disable-next-line @typescript-eslint/no-restricted-imports -- Mermaid renders locally.
import { useQuery } from "@tanstack/react-query";
import hljs from "highlight.js/lib/common";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";

/** Fenced code keeps its exact source, including when shown as a diagram. */
export const CodeBlock = memo(function CodeBlock({
  text,
  language,
}: {
  text: string;
  language: string;
}) {
  const [showSource, setShowSource] = useState(false);
  const isDiagram = language === "mermaid";
  const diagram = useQuery({
    queryKey: ["mermaid", text],
    queryFn: async () => {
      const { renderDiagram } = await import("../lib/diagram");
      return renderDiagram(text);
    },
    enabled: isDiagram,
    staleTime: Infinity,
    retry: false,
  });
  const showingDiagram = isDiagram && !showSource && Boolean(diagram.data);
  const highlighted = useMemo(
    () =>
      !showingDiagram && hljs.getLanguage(language)
        ? hljs.highlight(text, { language, ignoreIllegals: true }).value
        : null,
    [showingDiagram, language, text],
  );
  return (
    <div className="prose-code-block">
      <div className="prose-code-actions">
        <span className="prose-code-language">{language || "text"}</span>
        {isDiagram && (
          <Button
            variant="ghost"
            size="micro"
            onClick={() => {
              setShowSource(!showSource);
            }}
          >
            {showSource ? "Diagram" : "Source"}
          </Button>
        )}
        <CopyButton text={text} what="code" />
      </div>
      {isDiagram && !showSource && diagram.data ? (
        <div className="prose-diagram">
          <img src={diagram.data} alt="Mermaid diagram" />
        </div>
      ) : (
        <>
          {isDiagram && !showSource && (
            <p className="prose-code-status" role="status">
              {diagram.error
                ? `Could not render diagram: ${diagram.error.message}`
                : "Rendering diagram…"}
            </p>
          )}
          <pre className="prose-code">
            {highlighted === null ? (
              <code>{text}</code>
            ) : (
              // highlight.js escapes source text and adds only its own token markup.
              <code dangerouslySetInnerHTML={{ __html: highlighted }} />
            )}
          </pre>
        </>
      )}
    </div>
  );
});
