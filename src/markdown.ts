// Markdown for chat messages. Model output is untrusted: raw HTML stays text, markdown-it refuses
// javascript: and file: links, and images are off so a reply can't make the app fetch anything.
import MarkdownIt from "markdown-it";

const md = new MarkdownIt({ html: false, linkify: true, breaks: true }).disable("image");

export const renderMarkdown = (text: string): string => md.render(text);

/** The fenced code blocks, each with the language it names. */
export const fences = (text: string): { lang: string; code: string }[] =>
  md.parse(text, {}).filter((t) => t.type === "fence").map((t) => ({ lang: t.info.trim().split(/\s/)[0].toLowerCase(), code: t.content }));
