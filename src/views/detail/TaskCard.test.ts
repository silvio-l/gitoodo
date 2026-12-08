import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { QuestionEntry } from "../../core/types";
import { AnsweredProvider } from "../../state/answered";
import { TaskCard } from "./TaskCard";
import { saveTaskNote } from "./taskNote";

const TASK: QuestionEntry = {
  repo: "o/app",
  number: 838,
  title: "Delete the old App IDs",
  url: "https://forge.example/o/app/issues/838",
  last_commenter: "worker",
  waiting_since: "2026-11-10T10:00:00Z",
  blocks: [],
  kind: "issue",
  body: "Clean up.\n\n- [x] New build confirmed\n- [ ] Old App IDs deleted",
  checklist: [
    { index: 0, text: "New build confirmed", checked: true },
    { index: 1, text: "Old App IDs deleted", checked: false },
  ],
  comments: [],
};

function render(
  entry: QuestionEntry,
  item = { account: "a", repo: entry.repo, number: entry.number },
): string {
  return renderToStaticMarkup(
    createElement(
      AnsweredProvider,
      null,
      createElement(TaskCard, {
        item,
        entry,
        onBack: () => undefined,
      }),
    ),
  );
}

describe("task card", () => {
  it("shows the checklist as real checkboxes with the progress", () => {
    const html = render(TASK);
    expect(html).toContain('data-testid="task-checklist"');
    expect(html.match(/type="checkbox" class="task-check__box"/g)).toHaveLength(2);
    expect(html).toMatch(
      /data-testid="task-item-0-box"[^>]*checked=""|checked=""[^>]*data-testid="task-item-0-box"/,
    );
    expect(html).toContain("1 of 2 done");
    expect(html).toContain("1 item is still open.");
  });

  it("offers done, hand back, open in browser and the AI prompt, never an answer form", () => {
    const html = render(TASK);
    for (const id of [
      "task-done",
      "task-hand-back",
      "task-close-too-toggle",
      "detail-open-browser",
      "detail-ai-prompt",
    ]) {
      expect(html).toContain(`data-testid="${id}"`);
    }
    expect(html).not.toContain('data-testid="detail-send"');
    expect(html).toContain('data-kind="task"');
  });

  it("shows the description when the body has no checklist", () => {
    const html = render({ ...TASK, body: "Renew the certificate.", checklist: [] });
    expect(html).not.toContain('data-testid="task-checklist"');
    expect(html).toContain('data-testid="task-description"');
    expect(html).toContain("Renew the certificate.");
  });

  it("offers an optional note with both shortcuts in the footer", () => {
    const html = render(TASK);
    const footer = html.slice(html.indexOf('data-testid="task-footer"'));
    expect(footer).toContain('data-testid="task-note"');
    expect(footer).toContain("Note (optional)");
    expect(footer).toContain("For example, what the orchestrator should do instead");
    expect(footer).toMatch(/: Done · .*: Back to the orchestrator/);
    expect(footer.indexOf('data-testid="task-note"')).toBeLessThan(
      footer.indexOf('data-testid="task-hand-back"'),
    );
  });

  it("shows the kept draft of its own issue only", () => {
    saveTaskNote({ account: "a", repo: "o/app", number: 838 }, "Prüft das selbst");
    expect(render(TASK)).toContain(">Prüft das selbst</textarea>");
    expect(render(TASK, { account: "a", repo: "o/app", number: 839 })).not.toContain(
      "Prüft das selbst",
    );
    saveTaskNote({ account: "a", repo: "o/app", number: 838 }, "");
  });
});
