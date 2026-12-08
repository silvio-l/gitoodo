// Public, versioned home of docs/question-format.md (#703). site/build.ts renders the document to
// this address; the skill, the AGENTS.md section and the Rust constant
// `gitoodo_core::question::QUESTION_FORMAT_URL` carry the same text (tests/spec-url.test.ts).

/**
 * Site root of the website (#152): GitHub Pages under the custom domain gitoodo.com. site/build.ts
 * writes the host into the `CNAME` file of every build, so a publish keeps the domain.
 */
export const SITE_URL = "https://gitoodo.com/";

/** Stable URL of question format version 2; anchors are the heading slugs of the document. */
export const QUESTION_FORMAT_URL = `${SITE_URL}spec/questions/v2/`;
