//! Word lists of the context optimisation's rules (#2241), English and German, lower case.
//! Apart so the English spell check can skip them (`_typos.toml`): they hold word stems and
//! German words.

/// Word stems that mark a security, trust or check rule (English and German, lower case). A false
/// hit only protects an item; a miss could let the optimisation weaken a guard rail, so the list
/// errs on the broad side.
pub(super) const GUARD_STEMS: &[&str] = &[
    "secur",
    "sicher",
    "trust",
    "vertrau",
    "permission",
    "berechtig",
    "sandbox",
    "approv",
    "freigabe",
    "review",
    "secret",
    "geheim",
    "credential",
    "zugangsdat",
    "password",
    "passwort",
    "keychain",
    "schlüsselbund",
    "gate",
    "check",
    "prüf",
    "verif",
    "protect",
    "schutz",
    "signing",
    "signier",
    "privacy",
    "datenschutz",
    "licen",
    "lizenz",
    "never push",
    "nie pushen",
    "force-push",
    "force push",
];

/// Phrases that say a lesson holds everywhere.
pub(super) const EVERYWHERE: &[&str] = &[
    "every repositor",
    "any repositor",
    "all repositor",
    "each repositor",
    "jedem repositor",
    "allen repositor",
    "alle repositor",
    "jedes repositor",
];

/// Phrases that point at one repository.
pub(super) const THIS_REPO: &[&str] = &[
    "this repositor",
    "this repo ",
    "this repo.",
    "this repo,",
    "this project",
    "this codebase",
    "the codebase",
    "this app",
    "dieses repositor",
    "diesem repositor",
    "dieses projekt",
    "diesem projekt",
    "dieser codebasis",
];

/// Parts of a project's stack (#2241): languages, runtimes, databases, frameworks and their
/// tools. A lesson that names one holds only where the stack is used, so it is no lesson for every
/// repository. Whole words, lower case; general tools every worker uses (git, ssh, npm, node) are
/// not in it.
pub(super) const STACK_WORDS: &[&str] = &[
    "php",
    "composer",
    "php-cs-fixer",
    "phpunit",
    "phpstan",
    "symfony",
    "laravel",
    "mysql",
    "mysqld",
    "mariadb",
    "postgres",
    "postgresql",
    "redis",
    "bun",
    "bunx",
    "deno",
    "gradle",
    "maven",
    "kotlin",
    "clippy",
    "rustc",
    "rustfmt",
    "pytest",
    "django",
    "flask",
    "rails",
    "jest",
    "vitest",
    "webpack",
    "vite",
    "react",
    "svelte",
    "angular",
    "flutter",
    "xcodebuild",
    "cocoapods",
    "smtp",
    "saas",
];

/// Gitoodo's commands for working on Gitoodo itself, not on a worker's issue (#2241): a lesson
/// about one is a lesson of the Gitoodo repository.
pub(super) const DEVELOPER_COMMANDS: &[&str] = &[
    "gitoodo trace",
    "gitoodo doctor",
    "gitoodo debug",
    "gitoodo inspect",
    "gitoodo dump",
];

/// Verbs after a person's name ("Mara does not …"). English only: German writes every noun with a
/// capital letter, so a German noun before a verb would read as a name.
pub(super) const PERSON_VERBS: &[&str] = &[
    "does", "doesn't", "did", "didn't", "wants", "prefers", "likes", "asks", "asked", "expects",
    "decides", "decided", "creates", "reviews", "approves", "merges", "said", "says", "won't",
];

/// Verbs before a person's name ("ask Mara", "frag Mara").
pub(super) const PERSON_ADDRESS: &[&str] = &[
    "ask",
    "tell",
    "ping",
    "remind",
    "notify",
    "mention",
    "contact",
    "frag",
    "frage",
    "fragen",
    "bitte",
    "informiere",
];
