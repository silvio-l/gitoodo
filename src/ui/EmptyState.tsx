import type { HTMLAttributes } from "react";
import { join } from "./classNames";
import "./blocks.css";

/** Calm note in place of an empty list or while it loads (#489); never an error. */
export function EmptyState({
  className,
  ...rest
}: Omit<HTMLAttributes<HTMLParagraphElement>, "className"> & {
  readonly className?: string | undefined;
}) {
  return <p {...rest} className={join("empty-state", className)} />;
}
