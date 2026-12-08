import { defineMessages } from "./define";

/** Local deadline reminder: settings block and the overdue tag in the question list. */
export const reminder = defineMessages({
  de: {
    title: "Fristerinnerung",
    hint: "Eine Benachrichtigung auf diesem Gerät vor der Frist einer Frage an dich. Nichts wird im Issue gepostet.",
    enabled: "Vor der Frist erinnern",
    lead: "Zeitpunkt",
    leadDay: "1 Tag vorher",
    leadTwoHours: "2 Stunden vorher",
    overdue: "Überfällig",
  },
  en: {
    title: "Deadline reminder",
    hint: "A notification on this device before the deadline of a question to you. Nothing is posted to the issue.",
    enabled: "Remind before the deadline",
    lead: "Lead time",
    leadDay: "1 day before",
    leadTwoHours: "2 hours before",
    overdue: "Overdue",
  },
});
