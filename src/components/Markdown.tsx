import { memo, useContext, useMemo } from "react";
import ReactMarkdown, { defaultUrlTransform } from "react-markdown";
import type { Components } from "react-markdown";
import rehypeHighlight from "rehype-highlight";
import remarkBreaks from "remark-breaks";
import remarkGfm from "remark-gfm";
import { openLink } from "../lib/api";
import { MediaLinksContext, linkName } from "../lib/media";
import { CodeBlock } from "./CodeBlock";
import { FileLink } from "./FileLink";
import { isFileLink } from "../lib/links";
import { pathLook, rehypeFilePaths } from "../lib/paths";
import type { Fresh } from "../lib/pace";
import { rehypeSettle } from "../lib/settle";

function Link({ href, children }: { href?: string; children?: React.ReactNode }) {
  const media = useContext(MediaLinksContext);
  // A path or a file: URL opens the file in its app, with Ruddy's menu on right-click.
  if (href && isFileLink(href)) return <FileLink href={href}>{children}</FileLink>;
  return (
    <a
      href={href}
      onClick={(event) => {
        // Never leave the app's own page: a link to a page Ruddy shows opens in the Page
        // tab; any other opens in the browser (as does a page, with ⌘ held). Links to files
        // are FileLink's.
        event.preventDefault();
        if (!href) return;
        const name = linkName(href);
        const file = name ? media?.byName.get(name) : undefined;
        if (file) media?.open(file);
        else openLink(href, event);
      }}
    >
      {children}
    </a>
  );
}

/** Words between backticks. A name among them that is a media file of the project opens it. */
function Code({ className, children }: { className?: string; children?: React.ReactNode }) {
  const media = useContext(MediaLinksContext);
  const file = media && !className && typeof children === "string" ? media.byName.get(children.trim()) : undefined;
  const code = <code className={className}>{children}</code>;
  if (!file) return code;
  return (
    <button type="button" className="media-link" title={`Show ${file.path}`} onClick={() => media?.open(file)}>
      {code}
    </button>
  );
}

const COMPONENTS: Components = {
  pre: CodeBlock,
  // A path in code (as Claude Code writes them) acts as a link once it is found to name a file.
  code: ({ className, children, node }) =>
    pathLook(node) === "code" && typeof children === "string" ? (
      <FileLink href={children.trim()} look="code" plain={<Code className={className}>{children}</Code>}>
        <code className={className}>{children}</code>
      </FileLink>
    ) : (
      <Code className={className}>{children}</Code>
    ),
  a: ({ href, children, node }) =>
    // A whole path in plain text too; one that names nothing stays plain text.
    href && pathLook(node) === "bare" ? (
      <FileLink href={href} look="bare">
        {children}
      </FileLink>
    ) : (
      <Link href={href}>{children}</Link>
    ),
  // Wide tables scroll sideways inside their own box, not the whole thread.
  table: ({ children }) => (
    <div className="md-table">
      <table>{children}</table>
    </div>
  ),
  // Pictures are not fetched from the web for the reader; the link is there if they want
  // it. One that is a file of the project is shown under the reply, and the link opens it.
  img: ({ src, alt }) => (typeof src === "string" ? <Link href={src}>{alt || src}</Link> : null),
};

const REMARK = [remarkGfm, remarkBreaks];
// The library blanks every address but the web's and mail's; a file: link is a file of
// this computer, which FileLink opens (WebKit is never let to load one in the window).
const urlTransform = (url: string) => (/^file:/i.test(url.trim()) ? url : defaultUrlTransform(url));
const REHYPE = [rehypeHighlight, rehypeFilePaths];

const NOTHING_FRESH: readonly Fresh[] = [];

/**
 * An agent's text, drawn as Markdown. Raw HTML in the text is shown as text, never run.
 * Memoised because every thread update hands the view a fresh copy of every item.
 * `fresh`: words just shown, still settling (Said.tsx). `said`: the item the text is, for the view to find it by.
 */
export const Markdown = memo(function Markdown({ text, fresh = NOTHING_FRESH, said }: { text: string; fresh?: readonly Fresh[]; said?: string }) {
  const rehype = useMemo(() => (fresh.length ? [...REHYPE, [rehypeSettle, { fresh }] as const] : REHYPE), [fresh]);
  return (
    <div className="md" data-said={said}>
      <ReactMarkdown remarkPlugins={REMARK} rehypePlugins={rehype as typeof REHYPE} components={COMPONENTS} urlTransform={urlTransform}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
