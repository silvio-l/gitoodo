import { Component, type ErrorInfo, type ReactNode } from "react";
import { reportProblem } from "../core/log";
import { t } from "../i18n";
import { Button } from "./Button";
import "./CrashGuard.css";

interface Props {
  readonly children: ReactNode;
  /** Changes when the user goes elsewhere, which gives the view a fresh try. */
  readonly resetKey?: string;
}

interface State {
  readonly failed: boolean;
  readonly resetKey: string | undefined;
}

/**
 * A view that throws while drawing must never leave the window empty: it is replaced by a calm
 * note with "Reload", and the error goes to the app log. Going to another view tries again.
 */
export class CrashGuard extends Component<Props, State> {
  override state: State = { failed: false, resetKey: this.props.resetKey };

  static getDerivedStateFromError(): Partial<State> {
    return { failed: true };
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    return props.resetKey === state.resetKey ? null : { failed: false, resetKey: props.resetKey };
  }

  override componentDidCatch(error: unknown, info: ErrorInfo): void {
    const message = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
    const where = (info.componentStack ?? "").trim().split("\n", 1)[0]?.trim() ?? "";
    reportProblem(`view crashed: ${message}${where === "" ? "" : ` (${where})`}`);
  }

  override render(): ReactNode {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="crash-guard" role="alert" data-testid="crash-guard">
        <h2 className="crash-guard__title">{t("crash.title")}</h2>
        <p className="crash-guard__body">{t("crash.body")}</p>
        <Button
          variant="primary"
          onClick={() => {
            window.location.reload();
          }}
          data-testid="crash-guard-reload"
        >
          {t("crash.reload")}
        </Button>
      </div>
    );
  }
}
