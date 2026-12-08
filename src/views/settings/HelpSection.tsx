import { Fragment, useState } from "react";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { HELP_LABELS } from "../help/model";
import { useHelp } from "../help/useHelp";
import { Card } from "../../ui/Card";
import { ListRow } from "../../ui/ListRow";

/** "Hilfe & Feedback" in the settings (#212): the same entries as the "?" and the Help menu. */
export function HelpSection() {
  const { groups, activate } = useHelp();
  const [failed, setFailed] = useState(false);

  return (
    <section
      className="settings-section"
      aria-labelledby="settings-help-title"
      data-testid="settings-help"
    >
      <div className="section-header">
        {/* The page above shows the same title; this one only names the section. */}
        <h2
          className="visually-hidden"
          id="settings-help-title"
          aria-hidden="true"
          data-testid="settings-help-title"
        >
          {t("help.title")}
        </h2>
      </div>
      {groups.map((group) => (
        <Fragment key={group.id}>
          {group.id === "contact" && (
            <h3 className="settings-help__group" id="settings-help-contact">
              {t("help.groupContact")}
            </h3>
          )}
          <Card
            as="ul"
            aria-labelledby={group.id === "contact" ? "settings-help-contact" : undefined}
            data-testid={`settings-help-group-${group.id}`}
          >
            {group.entries.map((entry) => (
              <li key={entry.id}>
                <ListRow
                  label={
                    entry.kind === "link" ? (
                      <>
                        {t(HELP_LABELS[entry.id])}
                        <span className="visually-hidden">{t("help.opensBrowser")}</span>
                      </>
                    ) : (
                      t(HELP_LABELS[entry.id])
                    )
                  }
                  trailing={entry.kind === "link" ? "external" : "chevron"}
                  onClick={() => {
                    setFailed(false);
                    void activate(entry).then((opened) => {
                      setFailed(!opened);
                    });
                  }}
                  data-testid={`settings-help-item-${entry.id}`}
                />
              </li>
            ))}
          </Card>
        </Fragment>
      ))}
      {failed && <ErrorBar message={t("help.failed")} testId="settings-help-failed" />}
    </section>
  );
}
