// Approval policy browser demo handlers (#2135): shows the starter example in observation mode,
// performs lightweight client-side preview parsing matching `crates/core/src/approvals/policy.rs`,
// and simulates proposing `.gitoodo/approvals.yml` as a pull request.

import type {
  ApprovalAction,
  ApprovalGap,
  ApprovalObservation,
  ApprovalMode,
  ApprovalOutcome,
  ApprovalPolicyView,
  ApprovalPreview,
  ApprovalRule,
} from "../../core/api";
import type { CommandArgs } from "../platform";

const SUGGESTION = [
  "# Approval policy for pull requests (read from the default branch only).",
  "# Starts in `observe`: Gitoodo reports its decision without blocking merges.",
  "version: 1",
  "mode: observe",
  "",
  "# Files no rule names need one person, so nothing goes in unseen.",
  "default:",
  "  seats: 1",
  "  gitoodo: merges",
  "",
  "rules:",
  "  - purpose: Documentation may merge automatically after review",
  '    paths: ["docs/**", "*.md"]',
  "    seats: 0",
  "    gitoodo: merges",
  "    override:",
  "      - if: review != pass",
  "        seats: 1",
  "",
  "  - purpose: Large source changes need a human approval",
  '    paths: ["src/**"]',
  "    seats: 0",
  "    gitoodo: merges",
  "    override:",
  "      - if: lines > 400 or review != pass",
  "        seats: 1",
  "        exclude_authors: true",
].join("\n");

function parseInlineList(raw: string): string[] {
  const inner = raw.trim().replace(/^\[/, "").replace(/\]$/, "");
  return inner
    .split(",")
    .map((s) => s.trim().replace(/^["']|["']$/g, ""))
    .filter((s) => s !== "");
}

/** Lightweight demo preview parser matching the core's shape. */
export function demoParseApprovalPolicy(text: string): ApprovalPreview {
  const lines = text.split("\n");
  let mode: ApprovalMode = "observe";
  const problems: { line: number; message: string }[] = [];
  const rules: {
    purpose: string;
    paths: string[];
    seats: number;
    from: string[];
    exclude_authors: boolean;
    gitoodo: ApprovalAction;
    overrides: { if: string; line: number }[];
    line: number;
  }[] = [];
  let current: (typeof rules)[number] | null = null;
  let fallback: {
    seats: number;
    from: string[];
    exclude_authors: boolean;
    gitoodo: ApprovalAction;
  } | null = null;
  let inDefault = false;

  for (let i = 0; i < lines.length; i += 1) {
    const lineNo = i + 1;
    const raw = lines[i] ?? "";
    const noComment = raw.replace(/\s+#.*$/, "");
    if (noComment.trim() === "" || noComment.trim().startsWith("#")) continue;
    if (noComment.startsWith("\t")) {
      problems.push({ line: lineNo, message: "tabs are not allowed for indentation; use spaces" });
      continue;
    }
    const trimmed = noComment.trim();
    const modeMatch = /^mode:\s*(.+)$/.exec(trimmed);
    if (modeMatch !== null) {
      const val = (modeMatch[1] ?? "").trim().replace(/^["']|["']$/g, "");
      if (val === "observe" || val === "enforce") mode = val;
      else problems.push({ line: lineNo, message: "`mode` is `observe` or `enforce`" });
      continue;
    }
    if (!raw.startsWith(" ")) inDefault = false;
    if (/^default:\s*$/.test(noComment)) {
      fallback = { seats: 0, from: [], exclude_authors: false, gitoodo: "merges" };
      inDefault = true;
      continue;
    }
    if (inDefault && fallback !== null) {
      const seats = /^seats:\s*(\d+)$/.exec(trimmed);
      if (seats !== null) fallback.seats = Number(seats[1]);
      const action = /^gitoodo:\s*(merges|waits|blocks)$/.exec(trimmed);
      if (action !== null) fallback.gitoodo = action[1] as ApprovalAction;
      continue;
    }
    const purposeMatch = /^-\s+purpose:\s*(.+)$/.exec(trimmed);
    if (purposeMatch !== null) {
      current = {
        purpose: (purposeMatch[1] ?? "").trim().replace(/^["']|["']$/g, ""),
        paths: [],
        seats: 1,
        from: [],
        exclude_authors: false,
        gitoodo: "merges",
        overrides: [],
        line: lineNo,
      };
      rules.push(current);
      continue;
    }
    if (current !== null) {
      const pathsMatch = /^paths:\s*(.+)$/.exec(trimmed);
      if (pathsMatch !== null) {
        const val = pathsMatch[1] ?? "";
        current.paths = val.startsWith("[")
          ? parseInlineList(val)
          : [val.replace(/^["']|["']$/g, "")];
        continue;
      }
      const seatsMatch = /^seats:\s*(.+)$/.exec(trimmed);
      if (seatsMatch !== null) {
        const n = Number(seatsMatch[1]);
        if (Number.isInteger(n) && n >= 0 && n <= 10) current.seats = n;
        else problems.push({ line: lineNo, message: "`seats` is a whole number from 0 to 10" });
        continue;
      }
      const ifMatch = /^-\s+if:\s*(.+)$/.exec(trimmed);
      if (ifMatch !== null) {
        current.overrides.push({ if: (ifMatch[1] ?? "").trim(), line: lineNo });
        continue;
      }
      const actionMatch = /^gitoodo:\s*(.+)$/.exec(trimmed);
      if (actionMatch !== null) {
        const val = (actionMatch[1] ?? "").trim();
        if (val === "merges" || val === "waits" || val === "blocks") current.gitoodo = val;
        else problems.push({ line: lineNo, message: "`gitoodo` is `merges`, `waits` or `blocks`" });
        continue;
      }
      const exclMatch = /^exclude_authors:\s*(.+)$/.exec(trimmed);
      if (exclMatch !== null) {
        current.exclude_authors = (exclMatch[1] ?? "").trim() === "true";
      }
    }
  }

  if (problems.length > 0) {
    return { status: "broken", broken: { mode, problems } };
  }
  const typedRules: readonly ApprovalRule[] = rules;
  const open = (o: ApprovalOutcome) => o.seats === 0 && o.gitoodo === "merges";
  const gaps: ApprovalGap[] = [];
  if (fallback === null) gaps.push({ kind: "unreviewed", block: { kind: "no_default" } });
  else if (open(fallback)) gaps.push({ kind: "unreviewed", block: { kind: "default" } });
  for (const rule of rules) {
    if (open(rule)) {
      gaps.push({
        kind: "unreviewed",
        block: { kind: "rule", purpose: rule.purpose, line: rule.line },
      });
    }
  }
  return {
    status: "valid",
    policy: { mode, default: fallback, rules: typedRules, protected: [] },
    gaps,
  };
}

export const approvalPolicyHandlers: Readonly<Record<string, (args: CommandArgs) => unknown>> = {
  approval_policy: (): ApprovalPolicyView => ({
    branch: "main",
    found: null,
    preview: demoParseApprovalPolicy(SUGGESTION),
    suggestion: SUGGESTION,
    codeowners: null,
  }),
  approval_policy_preview: (args: CommandArgs): ApprovalPreview =>
    demoParseApprovalPolicy(typeof args["text"] === "string" ? args["text"] : ""),
  approval_observation: (args: CommandArgs): ApprovalObservation => {
    const repo = typeof args["repo"] === "string" ? args["repo"] : "demo/repo";
    return {
      observed: 12,
      agreement: 83,
      deviations: [
        {
          pull: 41,
          url: `https://forge.demo.test/${repo}/pulls/41`,
          kind: "waiting_but_merged",
          decision: "wait",
          outcome: { kind: "merged", by_gitoodo: false },
          missing: 1,
          approved: [],
          at: 1_700_000_000,
        },
        {
          pull: 37,
          url: `https://forge.demo.test/${repo}/pulls/37`,
          kind: "merge_but_closed",
          decision: "merge",
          outcome: { kind: "closed" },
          missing: 0,
          approved: ["maik"],
          at: 1_699_900_000,
        },
      ],
    };
  },
  propose_approval_policy: (args: CommandArgs) => {
    const repo = typeof args["repo"] === "string" ? args["repo"] : "demo/repo";
    return {
      number: 43,
      url: `https://forge.demo.test/${repo}/pulls/43`,
      branch: "gitoodo/approvals-1",
    };
  },
};
