// A one-line text with its code spans shown as code (#1645), for questions and option labels.
import { Fragment } from "react";
import { codeSpans } from "./inlineCode";
import "./InlineText.css";

export function InlineText({ text }: { readonly text: string }) {
  return (
    <>
      {codeSpans(text).map((piece) =>
        piece.code ? (
          <code key={piece.start} className="inline-code">
            {piece.text}
          </code>
        ) : (
          <Fragment key={piece.start}>{piece.text}</Fragment>
        ),
      )}
    </>
  );
}
