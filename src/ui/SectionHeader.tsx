import type { ReactNode } from "react";
import { join } from "./classNames";
import "./blocks.css";

/**
 * Title row of a section (#489): the heading on the start side, an optional quiet `meta` text and
 * the section's actions on the end side. `id` is what the section's `aria-labelledby` points at;
 * `hidden` keeps the heading for screen readers only when the page title already says it.
 */
export function SectionHeader({
  title,
  id,
  level = 3,
  hidden = false,
  testId,
  className,
  children,
}: {
  readonly title: ReactNode;
  readonly id: string;
  readonly level?: 2 | 3;
  readonly hidden?: boolean;
  readonly testId?: string | undefined;
  readonly className?: string | undefined;
  readonly children?: ReactNode;
}) {
  const Heading = level === 2 ? "h2" : "h3";
  return (
    <div className={join("section-header", className)}>
      <Heading
        className={hidden ? "visually-hidden" : "section-header__title"}
        id={id}
        data-testid={testId}
      >
        {title}
      </Heading>
      {children}
    </div>
  );
}
