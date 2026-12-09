import { useState } from "react";
import type { ComponentProps } from "react";
import type { ExtraProps } from "react-markdown";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";

/** Just enough of a syntax-tree node to read its text and class names. */
interface Node {
  type: string;
  value?: string;
  properties?: { className?: unknown };
  children?: Node[];
}

function textOf(node: Node | undefined): string {
  if (!node) return "";
  if (node.type === "text") return node.value ?? "";
  return (node.children ?? []).map(textOf).join("");
}

function languageOf(pre: Node | undefined): string | null {
  const names = pre?.children?.[0]?.properties?.className;
  if (!Array.isArray(names)) return null;
  const found = names.find((name): name is string => typeof name === "string" && name.startsWith("language-"));
  return found ? found.slice("language-".length) : null;
}

/** A fenced code block: its language, a switch for wrapping long lines, and a copy button. */
export function CodeBlock({ node, children }: ComponentProps<"pre"> & ExtraProps) {
  const [wrap, setWrap] = useState(false);
  const source = node as Node | undefined;
  const language = languageOf(source);
  const text = textOf(source).replace(/\n$/, "");

  return (
    <div className={wrap ? "codeblock wrap" : "codeblock"}>
      <div className="codeblock-head">
        <span className="lang">{language ?? "text"}</span>
        <button
          type="button"
          className="mini"
          aria-label="Wrap long lines"
          aria-pressed={wrap}
          title={wrap ? "Stop wrapping long lines" : "Wrap long lines"}
          onClick={() => setWrap(!wrap)}
        >
          <Icon name="wrap" small />
        </button>
        <CopyButton text={text} label="Copy code" />
      </div>
      <pre>{children}</pre>
    </div>
  );
}
