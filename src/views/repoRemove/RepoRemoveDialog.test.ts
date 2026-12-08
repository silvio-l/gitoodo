import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { LANGS, setLanguage } from "../../i18n";
import type { DeleteCheckResult, MissingRight, RemovePreview } from "../../core/api";
import { RepoRemoveView, type ViewProps } from "./RepoRemoveDialog";

const noop = () => undefined;

function props(over: Partial<ViewProps>): ViewProps {
  return {
    targets: [{ account: "a1", repo: "acme/app", forge: "github" }],
    previews: [
      {
        account: "a1",
        repo: "acme/app",
        rule: "active",
        running: 1,
        worktrees: 2,
        copy: null,
        worker_account: false,
      },
    ] satisfies RemovePreview[],
    loadError: null,
    clean: true,
    deleteOn: false,
    typed: "",
    checks: null,
    busy: null,
    error: null,
    onClean: noop,
    onDeleteOn: noop,
    onTyped: noop,
    onCancel: noop,
    onConfirm: noop,
    onRenew: noop,
    onRecheck: noop,
    ...over,
  };
}

const render = (over: Partial<ViewProps>) =>
  renderToStaticMarkup(createElement(RepoRemoveView, props(over)));

const check = (missing: readonly MissingRight[]): DeleteCheckResult => ({
  account: "a1",
  repo: "acme/app",
  forge: "github",
  check: {
    full_name: "acme/app",
    login: "maik",
    missing,
    scope_unknown: false,
    scope: "delete_repo",
    restore: "github_ninety_days",
    not_found: false,
  },
  error: null,
  worker_account: false,
});

/** The `<button>` with `testId`, as markup. */
function button(html: string, testId: string): string {
  const at = html.indexOf(`data-testid="${testId}"`);
  const start = html.lastIndexOf("<button", at);
  return html.slice(start, html.indexOf(">", at) + 1);
}

describe("removal dialog", () => {
  it("names the folder that goes to the trash with the local files", () => {
    const html = render({
      previews: [
        {
          account: "a1",
          repo: "acme/app",
          rule: "active",
          running: 0,
          worktrees: 0,
          copy: { path: "~/gitoodo/repos/acme/app", own: false },
          worker_account: false,
        },
      ],
    });
    expect(html).toContain('data-testid="repo-remove-clean"');
    expect(html).toContain("Also delete the files on this computer");
    expect(html).toContain("The folder ~/gitoodo/repos/acme/app goes to the trash.");
    expect(html).not.toContain("your own folder");
  });

  it("is an alertdialog; removing only is enabled and explains what happens", () => {
    const html = render({});
    expect(html).toContain('role="alertdialog"');
    expect(html).toContain('data-testid="repo-remove-running"');
    expect(html).toContain('data-testid="repo-remove-clean"');
    expect(html).not.toContain('data-testid="repo-remove-danger"');
    expect(button(html, "repo-remove-confirm")).not.toContain("disabled");
    // Cancel comes before the action, so it is the first button and never the destroying one.
    expect(html.indexOf("repo-remove-cancel")).toBeLessThan(html.indexOf("repo-remove-confirm"));
  });

  it("delete: checks the rights first, then waits for the right name", () => {
    expect(render({ deleteOn: true })).toContain('data-testid="repo-remove-checking"');
    const wrong = render({ deleteOn: true, checks: [check([])], typed: "acme/ap" });
    expect(wrong).toContain('data-testid="repo-remove-typed"');
    expect(wrong).toContain('aria-invalid="true"');
    expect(button(wrong, "repo-remove-confirm")).toContain("disabled");
    expect(wrong).toContain('data-testid="repo-remove-restore-github_ninety_days"');
    const right = render({ deleteOn: true, checks: [check([])], typed: "acme/app" });
    expect(button(right, "repo-remove-confirm")).not.toContain("disabled");
    expect(button(right, "repo-remove-confirm")).toContain("button--secondary");
  });

  it("a missing right is named and offers the token renewal", () => {
    const html = render({
      deleteOn: true,
      checks: [check([{ kind: "scope", scope: "delete_repo" }])],
      typed: "acme/app",
    });
    expect(html).toContain('data-testid="repo-remove-block-scope"');
    expect(html).toContain("delete_repo");
    expect(html).toContain('data-testid="repo-remove-renew"');
    expect(html).not.toContain('data-testid="repo-remove-typed"');
    expect(button(html, "repo-remove-confirm")).toContain("disabled");
  });

  it("a failed check offers a retry; a missing right does not", () => {
    const failed: DeleteCheckResult = {
      account: "a1",
      repo: "acme/app",
      forge: "github",
      check: null,
      error: "forge_unreachable",
      worker_account: false,
    };
    const html = render({ deleteOn: true, checks: [failed] });
    expect(html).toContain('data-testid="repo-remove-block-error"');
    expect(html).toContain('data-testid="repo-remove-recheck"');
    expect(render({ deleteOn: true, checks: [] })).not.toContain("repo-remove-recheck");
  });

  it("multi-select lists every name and asks for the count", () => {
    const targets = [
      { account: "a1", repo: "acme/a", forge: "gitea" as const },
      { account: "a1", repo: "acme/b", forge: "gitea" as const },
    ];
    const html = render({ targets, previews: [], deleteOn: true, checks: [], typed: "2" });
    expect(html).toContain('data-testid="repo-remove-names"');
    expect(html).toContain("acme/a");
    expect(html).toContain("acme/b");
    expect(html).toContain('data-testid="repo-remove-restore-never"');
    expect(button(html, "repo-remove-confirm")).not.toContain("disabled");
  });

  describe("speaks the user's language, not the engine's (#1315)", () => {
    afterEach(() => {
      setLanguage("de");
    });

    // The engine's words for the orchestration rule, reservations and the dispatcher's round.
    const engine = [
      /Regel|Reservierung|nächsten Runde|Dispatcher/,
      /\brule\b|reservation|next round|dispatcher/i,
      /规则|预留|调度器|下一轮/,
      /नियम|आरक्षण|डिस्पैचर|अगले दौर/,
      /\bregla\b|reservas|siguiente ronda|dispatcher/i,
      /قاعدت|الحجوزات|الموزّع|جولته/,
    ];

    it.each(LANGS)("%s: three short points, the mechanics behind a disclosure", (lang) => {
      setLanguage(lang);
      const html = render({ deleteOn: true, checks: [check([])] });
      for (const word of engine) expect(html).not.toMatch(word);
      const points = html.slice(html.indexOf("repo-remove__points"), html.indexOf("</ul>"));
      expect(points.split("<li>")).toHaveLength(4);
      expect(html).toContain('data-testid="repo-remove-details"');
      expect(html).toMatch(/<details[^>]*repo-remove__details(?![^>]*open)/);
    });
  });
});
