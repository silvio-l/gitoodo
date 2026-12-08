// The sanitized Markdown view of untrusted forge text (#2114: one renderer for the desktop and
// the phone). It has no texts and opens no links of its own: the caller passes the words it
// needs and how a link opens (the desktop through the core, the phone in the system browser),
// so the phone page does not pull in the desktop's catalogue and commands.

import { useMemo, type ReactNode } from "react";
import { parseMarkdown, prepareText, type Block, type Inline } from "./markdown";
import "./markdown.css";

/** What the view needs from its app: how a link opens and the few words it shows itself. */
export interface MarkdownHost {
  /** Opens an http(s) link (only those survive the parser). */
  readonly onOpen: (href: string) => void;
  /** The summary of a collapsed block that names none. */
  readonly detailsSummary: string;
  /** The spoken state of a task-list item: ticked, open. */
  readonly taskDone: string;
  readonly taskOpen: string;
}

interface Host extends MarkdownHost {
  readonly testId: string;
}

function renderInline(nodes: readonly Inline[], host: Host, key = ""): ReactNode[] {
  return nodes.map((node, i) => {
    const k = `${key}${String(i)}`;
    switch (node.type) {
      case "text":
        return node.text;
      case "break":
        return <br key={k} />;
      case "code":
        return <code key={k}>{node.text}</code>;
      case "kbd":
        return <kbd key={k}>{node.text}</kbd>;
      case "strong":
        return <strong key={k}>{renderInline(node.children, host, `${k}-`)}</strong>;
      case "em":
        return <em key={k}>{renderInline(node.children, host, `${k}-`)}</em>;
      case "sub":
        return <sub key={k}>{renderInline(node.children, host, `${k}-`)}</sub>;
      case "sup":
        return <sup key={k}>{renderInline(node.children, host, `${k}-`)}</sup>;
      case "link":
        return (
          <a
            key={k}
            href={node.href}
            title={node.href}
            onClick={(event) => {
              event.preventDefault();
              host.onOpen(node.href);
            }}
            data-testid={`${host.testId}-link-${k}`}
          >
            {renderInline(node.children, host, `${k}-`)}
          </a>
        );
    }
  });
}

function renderBlocks(blocks: readonly Block[], host: Host, key = ""): ReactNode[] {
  return blocks.map((block, i) => {
    const k = `${key}${String(i)}`;
    switch (block.type) {
      case "paragraph":
        return (
          <p key={k} dir="auto">
            {renderInline(block.children, host, `${k}-`)}
          </p>
        );
      case "heading":
        // Headings inside user text stay visually small and never compete with the card title.
        return (
          <p key={k} className="markdown__heading" dir="auto">
            {renderInline(block.children, host, `${k}-`)}
          </p>
        );
      case "code":
        return (
          <pre key={k}>
            <code>{block.text}</code>
          </pre>
        );
      case "quote":
        return <blockquote key={k}>{renderBlocks(block.children, host, `${k}-`)}</blockquote>;
      case "rule":
        return <hr key={k} />;
      case "details":
        // Collapsed as on the forge; the summary is what shows until it is opened.
        return (
          <details key={k} className="markdown__details">
            <summary dir="auto" data-testid={`${host.testId}-details-${k}`}>
              {block.summary.length > 0
                ? renderInline(block.summary, host, `${k}-s-`)
                : host.detailsSummary}
            </summary>
            {renderBlocks(block.children, host, `${k}-`)}
          </details>
        );
      case "list": {
        const items = block.items.map((item, j) => {
          const task = block.tasks?.[j] ?? null;
          return (
            <li
              key={`${k}-${String(j)}`}
              dir="auto"
              className={task === null ? undefined : "markdown__task"}
            >
              {task === null ? null : (
                // A ticked box of forge text is shown, never changed here (the task card ticks).
                <input
                  data-testid={`markdown-task-${k}-${String(j)}`}
                  type="checkbox"
                  className="markdown__box"
                  checked={task}
                  disabled
                  readOnly
                  aria-label={task ? host.taskDone : host.taskOpen}
                />
              )}
              {renderInline(item, host, `${k}-${String(j)}-`)}
            </li>
          );
        });
        return block.ordered ? <ol key={k}>{items}</ol> : <ul key={k}>{items}</ul>;
      }
    }
  });
}

/**
 * Sanitized Markdown of untrusted issue text; with `withoutQuestions` the question blocks go,
 * and Gitoodo's machine notes (HTML comments such as `gitoodo:auto`) never show.
 */
export function MarkdownView({
  text,
  withoutQuestions,
  testId,
  host,
}: {
  readonly text: string;
  readonly withoutQuestions: boolean;
  readonly testId: string;
  readonly host: MarkdownHost;
}) {
  const blocks = useMemo(
    () => parseMarkdown(prepareText(text, withoutQuestions)),
    [text, withoutQuestions],
  );
  if (blocks.length === 0) return null;
  return (
    <div className="markdown" data-testid={testId}>
      {renderBlocks(blocks, { ...host, testId })}
    </div>
  );
}
