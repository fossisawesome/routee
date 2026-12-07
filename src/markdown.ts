// Markdown for chat messages. Model output is untrusted: raw HTML stays text, markdown-it refuses
// javascript: and file: links, and images are off so a reply can't make the app fetch anything.
import MarkdownIt from "markdown-it";

const md = new MarkdownIt({ html: false, linkify: true, breaks: true }).disable("image");

export const renderMarkdown = (text: string): string => md.render(text);
