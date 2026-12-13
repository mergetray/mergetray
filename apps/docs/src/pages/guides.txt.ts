import { getCollection } from "astro:content";
import type { APIRoute } from "astro";

export const GET: APIRoute = async ({ site }) => {
  const base = new URL(import.meta.env.BASE_URL, site);
  const guides = await getCollection("docs", ({ data }) => !data.draft);
  const links = guides.sort((a, b) => a.id.localeCompare(b.id)).map(({ id, data }) => {
    const path = id === "index" ? "./" : `./${id}/`;
    return `- [${data.title}](${new URL(path, base)})`;
  });
  return new Response(["# MergeTray guides", "", ...links, ""].join("\n"));
};
