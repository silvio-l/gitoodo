import { EmptyTray } from "./Logo";
import { Button } from "./Button";
import "./Notice.css";

/** Centred empty or onboarding state: tray, title, text, optional primary action. */
export function Notice({
  testId,
  title,
  text,
  action,
}: {
  readonly testId: string;
  readonly title: string;
  readonly text: string;
  readonly action?: {
    readonly label: string;
    readonly onClick: () => void;
    readonly testId: string;
  };
}) {
  return (
    <div className="notice" data-testid={testId}>
      <EmptyTray />
      <h2 className="notice__title" data-testid="notice-title">
        {title}
      </h2>
      <p className="notice__text">{text}</p>
      {action !== undefined && (
        <Button variant="primary" onClick={action.onClick} data-testid={action.testId}>
          {action.label}
        </Button>
      )}
    </div>
  );
}
