/**
 * Raw HTML in a doc, drawn the way MergeTray shows GitHub's: cleaned into
 * Markdown by `githubMarkdown`, then into safe HTML from that Markdown alone,
 * never the source's own tags. Images are left without an address
 * (`data-remote`) for the editor to load through the core.
 */
import { escapeHtml } from "./contextDoc";
import { githubMarkdown, type ColorScheme } from "./githubMarkdown";
import { parseMarkdown, type Block, type Inline } from "./markdown";

/** `images`: whether https images can be loaded; otherwise they show their alt text. */
export function htmlBlockPreview(source: string, scheme: ColorScheme, images: boolean): string {
  const html = blocksHtml(parseMarkdown(githubMarkdown(source, scheme)), images);
  return html === "" ? '<p class="raw-empty">HTML</p>' : html;
}

function blocksHtml(blocks: readonly Block[], images: boolean): string {
  const inline = (parts: readonly Inline[]) => inlineHtml(parts, images);
  return blocks
    .map((block) => {
      switch (block.kind) {
        case "paragraph":
          return `<p>${inline(block.parts)}</p>`;
        case "heading":
          return `<p><strong>${inline(block.parts)}</strong></p>`;
        case "list": {
          const tag = block.ordered ? "ol" : "ul";
          const items = block.items
            .map((item) => {
              const box = item.checked === null ? "" : item.checked ? "☑ " : "☐ ";
              return `<li>${box}${blocksHtml(item.blocks, images)}</li>`;
            })
            .join("");
          return `<${tag}>${items}</${tag}>`;
        }
        case "table": {
          const row = (cells: readonly (readonly Inline[])[], tag: "th" | "td") =>
            `<tr>${cells.map((cell) => `<${tag}>${inline(cell)}</${tag}>`).join("")}</tr>`;
          return `<table>${row(block.headers, "th")}${block.rows.map((r) => row(r, "td")).join("")}</table>`;
        }
        case "details":
          return `<details${block.open ? " open" : ""}><summary>${inline(block.summary)}</summary>${blocksHtml(block.blocks, images)}</details>`;
        case "quote":
          return `<blockquote>${blocksHtml(block.blocks, images)}</blockquote>`;
        case "code":
          return `<pre><code>${escapeHtml(block.text)}</code></pre>`;
        case "rule":
          return "<hr>";
      }
    })
    .join("");
}

function inlineHtml(parts: readonly Inline[], images: boolean): string {
  return parts
    .map((part) => {
      switch (part.kind) {
        case "text":
          return escapeHtml(part.text).replace(/\n/g, "<br>");
        case "code":
          return `<code>${escapeHtml(part.text)}</code>`;
        case "strong":
          return `<strong>${inlineHtml(part.parts, images)}</strong>`;
        case "emphasis":
          return `<em>${inlineHtml(part.parts, images)}</em>`;
        case "strike":
          return `<s>${inlineHtml(part.parts, images)}</s>`;
        case "image":
          return images && /^https:\/\//i.test(part.href)
            ? `<img data-remote="${escapeHtml(part.href)}" alt="${escapeHtml(part.text)}" title="${escapeHtml(part.text)}" draggable="false">`
            : `<span class="raw-alt">${escapeHtml(part.text)}</span>`;
        case "link":
          return part.external
            ? `<a href="${escapeHtml(part.href)}" class="prose-link" title="${escapeHtml(part.href)}">${escapeHtml(part.text)}</a>`
            : escapeHtml(part.text);
      }
    })
    .join("");
}
