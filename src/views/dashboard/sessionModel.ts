import type { AgentKind, WorkerModelChoice } from "../../core/types";
import { t, type MessageKey } from "../../i18n";

const reasons: Readonly<Partial<Record<string, MessageKey>>> = {
  unknown_or_unavailable_model: "workers.modelUnavailable",
  not_offered: "workers.modelNotOffered",
  older_version: "workers.modelOlder",
  unknown: "workers.modelUnreported",
  refused: "workers.modelRefused",
  refused_by_agent: "workers.modelRefused",
};

export function sessionModelText(
  { model, rule, fallback }: WorkerModelChoice,
  agent: AgentKind | null | undefined,
): string {
  let source: string;
  switch (rule.kind) {
    case "default":
      source = t("workers.modelDefault");
      break;
    case "label":
      source = t("workers.modelLabel", { label: rule.label });
      break;
    case "table": {
      const labels = {
        size_s: "size:s",
        size_m: "size:m",
        size_l: "size:l",
        ui: "area:ui",
        docs: t("help.docs"),
      };
      source = t("workers.modelTable", { rows: rule.properties.map((p) => labels[p]).join(", ") });
      break;
    }
  }
  const line = t("workers.modelLine", {
    model: model ?? t(agent === "acp" ? "workers.modelUnknown" : "workers.modelAgentDefault"),
    rule: source,
  });
  if (!fallback) return line;
  const reason = reasons[fallback.reason];
  return [
    line,
    t("workers.modelFallback", {
      requested: fallback.requested,
      reason: reason ? t(reason) : fallback.reason,
    }),
  ].join(" · ");
}
