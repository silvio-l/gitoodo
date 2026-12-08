import type { HTMLAttributes } from "react";
import { join } from "./classNames";
import "./blocks.css";

/**
 * Small status label (#489). `neutral` for plain facts, `selected` for a confirmed state in the
 * accent, `outline` for a calm hint that the row below explains, `waiting` for something the user
 * has to do (magenta), `stale` for an outdated state, `error` for a failed step (ink, never red)
 * and `danger` only for failing checks.
 */
export type ChipTone =
  "neutral" | "selected" | "outline" | "stale" | "error" | "waiting" | "danger";

export function Chip({
  tone = "neutral",
  className,
  ...rest
}: Omit<HTMLAttributes<HTMLSpanElement>, "className"> & {
  readonly tone?: ChipTone;
  readonly className?: string | undefined;
}) {
  return <span {...rest} className={join(`chip chip--${tone}`, className)} />;
}
