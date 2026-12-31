import { useCommentImage, useSessionImage, useStreamDeviceContext } from "../api/queries";
import { Checkbox } from "./Checkbox";
import { createContext, memo, useContext, type ReactNode } from "react";
import { useMutation } from "@tanstack/react-query";
import type { SessionId } from "../bindings/SessionId";
import { apiErrorOf, backend } from "../api";
import { parseMarkdown, type Block, type Inline } from "../lib/markdown";
import { taskBoxes } from "../lib/markdownTasks";
import { entityLink } from "../lib/entityLinks";
import { CodeBlock } from "./CodeBlock";
import { EntityCard } from "./EntityCard";

export const ImageSession = createContext<SessionId | null>(null);
/** Whether https images load through the core, as they do in pull request comments. */
export const CommentImages = createContext(false);

/** Task boxes as one render numbers them, in the order `taskBoxes` finds them. */
interface Tasks {
  next: number;
  /** Tick or untick the task at this index; null when the boxes are read-only. */
  onTask: ((index: number, checked: boolean) => void) | null;
  /** Why read-only boxes can't be ticked, when there's a reason to give. */
  readOnly: string | null;
}

/** Whether text is being typed on, so each new word fades in. */
const Typed = createContext(false);

/** Text a person, an agent, or an issue tracker wrote, shown as Markdown.
 * With `onTask`, its task boxes can be ticked; `readOnlyReason` says why
 * they can't be when they're read-only. */
export const Prose = memo(function Prose({
  text,
  muted = false,
  onTask = null,
  readOnlyReason = null,
  streaming = false,
  typed = false,
}: {
  text: string;
  muted?: boolean;
  onTask?: ((index: number, checked: boolean) => void) | null;
  readOnlyReason?: string | null;
  streaming?: boolean;
  /** Fade in words and blocks as they're added. */
  typed?: boolean;
}) {
  const blocks = parseMarkdown(text);
  // Boxes the source scan and the parser disagree on stay read-only.
  const tickable = onTask !== null && countTasks(blocks) === taskBoxes(text).length;
  const tasks: Tasks = {
    next: 0,
    onTask: tickable ? onTask : null,
    readOnly: tickable ? null : readOnlyReason,
  };
  return (
    <div
      className={["prose", muted && "prose-muted", typed && "prose-typed"]
        .filter(Boolean)
        .join(" ")}
    >
      <Typed value={typed}>{renderBlocks(blocks, tasks, streaming)}</Typed>
    </div>
  );
});

/** Words that may still be fading in. Earlier ones join the settled text. */
const FADING_WORDS = 40;

function TextRun({ text }: { text: string }) {
  const typed = useContext(Typed);
  if (!typed) return <span>{text}</span>;
  const words = text.match(/\s*\S+\s*?|\s+/g) ?? [];
  const settled = Math.max(0, words.length - FADING_WORDS);
  return (
    <>
      <span>{words.slice(0, settled).join("")}</span>
      {words.slice(settled).map((word, index) => (
        <span key={settled + index} className="typed-word">
          {word}
        </span>
      ))}
    </>
  );
}

function countTasks(blocks: readonly Block[]): number {
  let count = 0;
  for (const block of blocks) {
    if (block.kind === "list")
      for (const item of block.items)
        count += (item.checked === null ? 0 : 1) + countTasks(item.blocks);
    else if (block.kind === "quote" || block.kind === "details") count += countTasks(block.blocks);
  }
  return count;
}

function renderBlocks(blocks: readonly Block[], tasks: Tasks, streaming = false): ReactNode[] {
  return blocks.map((block, index) => renderBlock(block, index, tasks, streaming));
}

function renderBlock(block: Block, key: number, tasks: Tasks, streaming = false): ReactNode {
  switch (block.kind) {
    case "code":
      return (
        <CodeBlock
          key={key}
          text={block.text}
          language={block.language}
          streaming={streaming && block.unclosed === true}
        />
      );
    case "paragraph":
      return <p key={key}>{renderInlines(block.parts)}</p>;
    case "table":
      return (
        <div key={key} className="prose-table-wrap">
          <table>
            <thead>
              <tr>
                {block.headers.map((cell, index) => (
                  <th key={index} scope="col">
                    {renderInlines(cell, true)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {block.rows.map((row, index) => (
                <tr key={index}>
                  {row.map((cell, cellIndex) => (
                    <td key={cellIndex}>{renderInlines(cell, true)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case "heading": {
      const Heading = block.level <= 1 ? "h3" : block.level === 2 ? "h4" : "h5";
      return <Heading key={key}>{renderInlines(block.parts)}</Heading>;
    }
    case "list": {
      const items = block.items.map((item, index) => {
        if (item.checked === null)
          return <li key={index}>{renderBlocks(item.blocks, tasks, streaming)}</li>;
        const task = tasks.next;
        tasks.next += 1;
        const { onTask, readOnly } = tasks;
        return (
          <li key={index} className="prose-task">
            <span title={readOnly ?? undefined}>
              <Checkbox
                compact
                hideLabel
                checked={item.checked}
                disabled={onTask === null}
                label={readOnly === null ? "Task" : `Task. ${readOnly}`}
                onChange={(checked) => {
                  onTask?.(task, checked);
                }}
              />
            </span>
            <div>{renderBlocks(item.blocks, tasks, streaming)}</div>
          </li>
        );
      });
      return block.ordered ? (
        <ol key={key} start={block.start}>
          {items}
        </ol>
      ) : (
        <ul key={key}>{items}</ul>
      );
    }
    case "details":
      return (
        <details key={key} open={block.open}>
          <summary>{renderInlines(block.summary)}</summary>
          {renderBlocks(block.blocks, tasks, streaming)}
        </details>
      );
    case "quote":
      return <blockquote key={key}>{renderBlocks(block.blocks, tasks, streaming)}</blockquote>;
    case "rule":
      return <hr key={key} />;
  }
}

function renderInlines(parts: readonly Inline[], inTable = false): ReactNode[] {
  return parts.map((part, index) => renderInline(part, index, inTable));
}

function renderInline(part: Inline, key: number, inTable = false): ReactNode {
  switch (part.kind) {
    case "text":
      return <TextRun key={key} text={part.text} />;
    case "code":
      return <code key={key}>{part.text}</code>;
    case "strong":
      return <strong key={key}>{renderInlines(part.parts, inTable)}</strong>;
    case "emphasis":
      return <em key={key}>{renderInlines(part.parts, inTable)}</em>;
    case "strike":
      return <s key={key}>{renderInlines(part.parts, inTable)}</s>;
    case "image":
      return <MarkdownImage key={key} image={part} compact={inTable} />;
    case "link": {
      // A stream Dingus names, or one someone picked to ask about (`lib/streamMention.ts`).
      const entity = part.external ? null : entityLink(part.href);
      if (entity !== null) return <EntityCard key={key} entity={entity} text={part.text} />;
      return part.external ? (
        <a
          key={key}
          href={part.href}
          className="prose-link"
          onClick={(event) => {
            event.preventDefault();
            void backend.openUrl(part.href);
          }}
        >
          {part.text}
        </a>
      ) : (
        <FileLink key={key} href={part.href} text={part.text} />
      );
    }
  }
}

export function MarkdownImage({
  image,
  compact = false,
}: {
  image: Extract<Inline, { kind: "image" }>;
  compact?: boolean;
}) {
  const sessionId = useContext(ImageSession);
  const deviceId = useStreamDeviceContext();
  const preview = useSessionImage(sessionId, image.href, !image.external);
  const loadsRemote = useContext(CommentImages) && /^https:\/\//i.test(image.href);
  const remote = useCommentImage(image.href, loadsRemote, deviceId);
  if (image.external && remote.data !== undefined)
    return (
      <img
        className="prose-image"
        src={remote.data}
        alt={image.text}
        title={image.text}
        loading="lazy"
      />
    );
  if (image.external)
    return (
      <a
        className="prose-link"
        href={image.href}
        title={remote.error ? `${image.href}\n${apiErrorOf(remote.error).message}` : image.href}
        onClick={(event) => {
          event.preventDefault();
          void backend.openUrl(image.href);
        }}
      >
        {compact ? image.text : `Open image: ${image.text}`}
      </a>
    );
  return preview.data ? (
    <img className="prose-image" src={preview.data} alt={image.text} loading="lazy" />
  ) : (
    <span title={image.href}>
      {image.text}
      {preview.error && `: ${apiErrorOf(preview.error).message}`}
    </span>
  );
}

/** Parses a local file link destination for a session, rejecting remote hosts,
 * unsupported URI schemes, and malformed percent-escapes. */
export function parseSessionFileLink(href: string): string | null {
  const cleaned = href.replace(/:\d+(?::\d+)?$|#L\d+(?:C\d+)?(?:-L\d+)?$/g, "");
  if (cleaned === "") return null;
  if (/^file:\/\//i.test(cleaned)) {
    try {
      const url = new URL(cleaned);
      if (url.host !== "" && url.host !== "localhost") return null;
      const decoded = decodeURIComponent(url.pathname);
      return decoded === "" ? null : decoded;
    } catch {
      return null;
    }
  }
  if (/^[a-z][a-z0-9+.-]*:/i.test(cleaned)) return null;
  try {
    const decoded = decodeURIComponent(cleaned);
    return decoded === "" ? null : decoded;
  } catch {
    return null;
  }
}

function FileLink({ href, text }: { href: string; text: string }) {
  const sessionId = useContext(ImageSession);
  const deviceId = useStreamDeviceContext();
  const parsedPath =
    sessionId === null || deviceId !== undefined ? null : parseSessionFileLink(href);
  const reveal = useMutation({
    mutationFn: async () => {
      if (sessionId === null || parsedPath === null) {
        throw new Error("File link is outside a session working folder");
      }
      const verified = await backend.sessionFilePath(sessionId, parsedPath);
      await backend.revealPath(verified);
    },
  });
  if (sessionId === null || parsedPath === null) {
    return <span>{text}</span>;
  }
  return (
    <>
      <button
        type="button"
        className="prose-link"
        title={`Show in Finder: ${href}`}
        onClick={() => {
          reveal.mutate();
        }}
        disabled={reveal.isPending}
        aria-busy={reveal.isPending}
      >
        {reveal.isPending ? "Opening… " : ""}
        {text}
      </button>
      {reveal.error && <span role="alert"> {apiErrorOf(reveal.error).message}</span>}
    </>
  );
}
