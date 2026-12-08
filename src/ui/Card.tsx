import type { HTMLAttributes } from "react";
import { join } from "./classNames";
import "./blocks.css";

/**
 * Framed group of rows or content (#489). `as="ul"` for lists of rows; neighbours are separated
 * by a hairline, so rows never draw their own borders.
 */
export function Card({
  as: Tag = "div",
  className,
  ...rest
}: Omit<HTMLAttributes<HTMLElement>, "className"> & {
  readonly as?: "div" | "ul" | "ol" | "section";
  readonly className?: string | undefined;
}) {
  return <Tag {...rest} className={join("card", className)} />;
}
