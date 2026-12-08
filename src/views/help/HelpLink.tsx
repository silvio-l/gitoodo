import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { useHelpCenter } from "./HelpCenter";
import type { HelpTarget } from "./topics";
import "./HelpLink.css";

/**
 * Contextual help of a view or element: a quiet "?" that opens the help center on the topic (and
 * section) that explains it. With `children` it shows them as text next to the icon.
 */
export function HelpLink({
  target,
  about,
  testId,
  children,
}: {
  readonly target: HelpTarget;
  /** What the help is about, as the view names it; part of the accessible name. */
  readonly about: string;
  readonly testId: string;
  readonly children?: string;
}) {
  const { open } = useHelpCenter();
  const label = t("guide.about", { topic: about });
  return (
    <button
      type="button"
      className={children === undefined ? "help-link" : "help-link help-link--text"}
      aria-label={label}
      title={label}
      onClick={() => {
        open(target);
      }}
      data-testid={testId}
    >
      <Icon name="help" />
      {children !== undefined && <span aria-hidden="true">{children}</span>}
    </button>
  );
}
