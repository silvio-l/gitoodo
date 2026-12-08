// The guides (MKT-044): one task-oriented page per search intent, written for the web docs below
// site/docs/pages/<lang>/guides/<slug>.md, in navigation order. The slug is the page's address.
// Kept free of imports: copy.ts names the guides, and the site build's type check must not pull in
// the app sources that registry.ts reads the help topics from.

export const GUIDES = [
  "self-hosted-forges",
  "github-issues-to-pull-requests",
  "safe-auto-merge",
  "parallel-coding-agents",
  "switch-from-another-agent-app",
] as const;

export type GuidePage = (typeof GUIDES)[number];
