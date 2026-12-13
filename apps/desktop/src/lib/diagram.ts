import mermaid from "mermaid";

mermaid.initialize({
  startOnLoad: false,
  securityLevel: "strict",
  suppressErrorRendering: true,
  theme: "neutral",
});

export async function renderDiagram(text: string): Promise<string> {
  const { svg } = await mermaid.render(`mermaid-${crypto.randomUUID()}`, text);
  const document = new DOMParser().parseFromString(svg, "image/svg+xml");
  const image = document.querySelector("svg");
  if (image) {
    image.setAttribute("width", String(image.viewBox.baseVal.width));
    image.setAttribute("height", String(image.viewBox.baseVal.height));
  }
  // An image keeps SVG scripts, links, and external resources inactive.
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(document))}`;
}
