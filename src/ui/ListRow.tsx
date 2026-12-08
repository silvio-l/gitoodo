import type { ButtonHTMLAttributes, ReactNode } from "react";
import { Icon } from "./Icon";
import { join } from "./classNames";
import { titleWhenTruncated } from "./truncation";
import "./blocks.css";

/**
 * One tappable row of a list (#489): optional leading mark, the label with its value on the end
 * side, and a trailing chevron (opens a sub-page) or external mark (opens the browser). At least
 * 44 px high; the surrounding `Card` draws the separators.
 */
export function ListRow({
  label,
  value,
  leading,
  trailing = "none",
  labelClassName,
  valueClassName,
  valueTestId,
  className,
  fullLabel,
  onPointerEnter,
  ...rest
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className" | "type" | "value"> & {
  readonly label: ReactNode;
  readonly value?: ReactNode;
  readonly leading?: ReactNode;
  readonly trailing?: "chevron" | "external" | "none";
  readonly labelClassName?: string | undefined;
  readonly valueClassName?: string | undefined;
  readonly valueTestId?: string | undefined;
  readonly className?: string | undefined;
  /**
   * The label's full text as a tooltip, shown only while the label is cut off: a tooltip
   * repeating a name that shows in full would only cover the next row.
   */
  readonly fullLabel?: string | undefined;
}) {
  return (
    <button
      {...rest}
      type="button"
      className={join("list-row", className)}
      onPointerEnter={(event) => {
        if (fullLabel !== undefined) {
          const label = event.currentTarget.querySelector(".list-row__label");
          event.currentTarget.title = titleWhenTruncated(label, fullLabel);
        }
        onPointerEnter?.(event);
      }}
    >
      {leading}
      <span className="list-row__text">
        <span className={join("list-row__label", labelClassName)}>{label}</span>
        {value !== undefined && (
          <span className={join("list-row__value", valueClassName)} data-testid={valueTestId}>
            {value}
          </span>
        )}
      </span>
      {trailing !== "none" && <Icon name={trailing} />}
    </button>
  );
}
