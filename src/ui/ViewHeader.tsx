import type { ReactNode, Ref } from "react";
import { PAGE_HEADING } from "./focusRescue";
import "./blocks.css";

/**
 * Title row of a main view (#493): the view's heading with a quiet subtitle and an optional meta
 * line on the start side, status and actions on the end side. Chat, orchestrator and dashboard
 * share it, so every view opens the same way.
 */
export function ViewHeader({
  title,
  id,
  headingRef,
  testId,
  subtitle,
  meta,
  metaTestId,
  className,
  children,
}: {
  readonly title: ReactNode;
  /** What the view's `aria-labelledby` points at. */
  readonly id?: string | undefined;
  /**
   * Makes the heading a focus target (#729): a subpage switch moves focus there, and so does
   * opening the page from a control that leaves with the previous one (#1136).
   */
  readonly headingRef?: Ref<HTMLHeadingElement> | undefined;
  readonly testId: string;
  readonly subtitle?: ReactNode;
  /** A second quiet line, e.g. when the data was fetched. */
  readonly meta?: ReactNode;
  readonly metaTestId?: string | undefined;
  /** The view's own margins around the header. */
  readonly className?: string | undefined;
  /** Status and actions on the end side. */
  readonly children?: ReactNode;
}) {
  return (
    <header
      data-testid={`${testId}-header`}
      className={className === undefined ? "view-header" : `view-header ${className}`}
    >
      <div className="view-header__titles">
        <h2
          className="view-header__title"
          id={id}
          ref={headingRef}
          tabIndex={headingRef === undefined ? undefined : -1}
          {...(headingRef === undefined ? {} : { [PAGE_HEADING]: "" })}
          data-testid={testId}
        >
          {title}
        </h2>
        {subtitle !== undefined && subtitle !== null && subtitle !== false && (
          <p className="view-header__subtitle">{subtitle}</p>
        )}
        {meta !== undefined && meta !== null && (
          <p className="view-header__subtitle" data-testid={metaTestId}>
            {meta}
          </p>
        )}
      </div>
      {children !== undefined && children !== null && children !== false && (
        <div className="view-header__end">{children}</div>
      )}
    </header>
  );
}
