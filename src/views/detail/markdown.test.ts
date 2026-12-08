import { describe, expect, it } from "vitest";
import { bodyKind, parseInline, parseMarkdown, prepareText, safeHref } from "./markdown";

describe("safeHref", () => {
  it("allows only absolute http(s) links", () => {
    expect(safeHref("https://forge.example/a")).toBe("https://forge.example/a");
    expect(safeHref("http://x.test")).toBe("http://x.test/");
    expect(safeHref("javascript:alert(1)")).toBeUndefined();
    expect(safeHref("data:text/html,x")).toBeUndefined();
    expect(safeHref("/relative")).toBeUndefined();
  });
});

describe("parseInline", () => {
  it("keeps links with a safe target and drops unsafe ones to their text", () => {
    expect(parseInline("[ok](https://a.test/x) [bad](javascript:alert(1))")).toEqual([
      { type: "link", href: "https://a.test/x", children: [{ type: "text", text: "ok" }] },
      { type: "text", text: " bad)" },
    ]);
  });

  it("links bare and angle URLs, keeps other raw HTML as text", () => {
    expect(parseInline("see https://a.test/p. <u>x</u>")).toEqual([
      { type: "text", text: "see " },
      {
        type: "link",
        href: "https://a.test/p",
        children: [{ type: "text", text: "https://a.test/p" }],
      },
      { type: "text", text: ". <u>x</u>" },
    ]);
  });

  it("parses code, strong and emphasis", () => {
    expect(parseInline("`a*b` **bold** _it_")).toEqual([
      { type: "code", text: "a*b" },
      { type: "text", text: " " },
      { type: "strong", children: [{ type: "text", text: "bold" }] },
      { type: "text", text: " " },
      { type: "em", children: [{ type: "text", text: "it" }] },
    ]);
  });
});

describe("parseMarkdown", () => {
  it("splits headings, lists, quotes, fences and paragraphs", () => {
    const blocks = parseMarkdown("# Title\n\n- one\n- two\n\n> quoted\n\n```\n<script>\n```\ntext");
    expect(blocks.map((b) => b.type)).toEqual(["heading", "list", "quote", "code", "paragraph"]);
    expect(blocks[3]).toEqual({ type: "code", text: "<script>" });
  });
});

describe("prepareText", () => {
  const card =
    'Intro\n<!-- gitoodo:questions v2 id="x" kind="worker" -->\n1. Q?\n<!-- /gitoodo:questions -->\nEnd';

  it("drops question blocks for the card and only the markers otherwise", () => {
    expect(prepareText(card, true)).toBe("Intro\n\nEnd");
    expect(prepareText(card.split("<!-- /gitoodo:questions")[0] ?? "", true)).toBe("Intro");
    expect(prepareText(card, false)).toBe("Intro\n\n1. Q?\n\nEnd");
    expect(prepareText("a <!-- hidden --> b", false)).toBe("a  b");
  });
});

describe("the forges' safe HTML", () => {
  // Triage's note in the layout it has on #1403 (no blank line before `</details>`), in English.
  const triageNote = [
    "<details>",
    "<summary>Triage: feature, priority P2, size medium</summary>",
    "",
    "Priority: matters to every user  ",
    "Ready for a worker.  ",
    "Labels set: `type:feature`, `priority:p2`",
    "",
    "<sub>Set by Gitoodo's triage with a small model. Change or remove a label and your choice stays.</sub>",
    "</details>",
    "<!-- gitoodo:triage v1 type=feature priority=p2 size=m readiness=ready -->",
    "",
    "<!-- gitoodo:auto -->",
  ].join("\n");

  it("folds triage's note as the forge does, without a tag left as text", () => {
    const blocks = parseMarkdown(prepareText(triageNote, false));
    expect(blocks).toHaveLength(1);
    const [details] = blocks;
    expect(details?.type).toBe("details");
    if (details?.type !== "details") return;
    expect(details.summary).toEqual([
      { type: "text", text: "Triage: feature, priority P2, size medium" },
    ]);
    expect(details.children.map((b) => b.type)).toEqual(["paragraph", "paragraph"]);
    expect(details.children[1]).toEqual({
      type: "paragraph",
      children: [
        {
          type: "sub",
          children: [
            {
              type: "text",
              text: "Set by Gitoodo's triage with a small model. Change or remove a label and your choice stays.",
            },
          ],
        },
      ],
    });
    expect(JSON.stringify(blocks)).not.toMatch(/<\/?(details|summary|sub)>|<!--/);
  });

  it("takes the same note in its current form, and text after the block goes on", () => {
    const current = triageNote.replace("</sub>\n</details>\n", "</sub>\n\n</details>\n\n");
    expect(parseMarkdown(prepareText(current, false)).map((b) => b.type)).toEqual(["details"]);
    const after = parseMarkdown("<details><summary>a</summary>b</details> tail\nmore");
    expect(after.map((b) => b.type)).toEqual(["details", "paragraph"]);
  });

  it("knows sub, sup and br and nests details; any other tag stays text", () => {
    expect(parseInline("H<sub>2</sub>O x<sup>2</sup> a<br>b<br />c")).toEqual([
      { type: "text", text: "H" },
      { type: "sub", children: [{ type: "text", text: "2" }] },
      { type: "text", text: "O x" },
      { type: "sup", children: [{ type: "text", text: "2" }] },
      { type: "text", text: " a" },
      { type: "break" },
      { type: "text", text: "b" },
      { type: "break" },
      { type: "text", text: "c" },
    ]);
    expect(parseInline('<sub onclick="x">a</sub><script>b</script>')).toEqual([
      { type: "text", text: '<sub onclick="x">a</sub><script>b</script>' },
    ]);
    const nested = parseMarkdown(
      "<details open>\n<summary>outer</summary>\n\n<details>\n<summary>inner</summary>\n\nx\n</details>\n\ny\n</details>",
    );
    expect(nested).toHaveLength(1);
    const outer = nested[0];
    if (outer?.type !== "details") throw new Error("no details");
    expect(outer.children.map((b) => b.type)).toEqual(["details", "paragraph"]);
    // A block without a summary, and a stray closing tag.
    expect(parseMarkdown("<details>\nhidden\n</details>\n</details>")).toEqual([
      {
        type: "details",
        summary: [],
        children: [{ type: "paragraph", children: [{ type: "text", text: "hidden" }] }],
      },
    ]);
  });

  it("knows kbd, b/strong, i/em and code; unclosed or attributed tags stay text", () => {
    expect(
      parseInline(
        "<kbd>Ctrl</kbd> <b>a</b> <STRONG>b</STRONG> <i>c</i> <em>d</em> <code>x<y</code>",
      ),
    ).toEqual([
      { type: "kbd", text: "Ctrl" },
      { type: "text", text: " " },
      { type: "strong", children: [{ type: "text", text: "a" }] },
      { type: "text", text: " " },
      { type: "strong", children: [{ type: "text", text: "b" }] },
      { type: "text", text: " " },
      { type: "em", children: [{ type: "text", text: "c" }] },
      { type: "text", text: " " },
      { type: "em", children: [{ type: "text", text: "d" }] },
      { type: "text", text: " " },
      { type: "code", text: "x<y" },
    ]);
    expect(parseInline("<b><i>both</i></b>")).toEqual([
      { type: "strong", children: [{ type: "em", children: [{ type: "text", text: "both" }] }] },
    ]);
    expect(parseInline("<b>open and <i>never</b> closed")).toEqual([
      { type: "strong", children: [{ type: "text", text: "open and <i>never" }] },
      { type: "text", text: " closed" },
    ]);
    expect(parseInline("<b>no end <kbd>x")).toEqual([{ type: "text", text: "<b>no end <kbd>x" }]);
    expect(parseInline('<b onmouseover="x()">a</b><img src=x onerror=alert(1)>')).toEqual([
      { type: "text", text: '<b onmouseover="x()">a</b><img src=x onerror=alert(1)>' },
    ]);
    expect(parseInline("<code><script>alert(1)</script></code>")).toEqual([
      { type: "code", text: "<script>alert(1)</script>" },
    ]);
  });

  it("tells a body of only question blocks from an empty one", () => {
    const block = '<!-- gitoodo:questions v2 id="q1" -->\n1. Why?\n<!-- /gitoodo:questions -->';
    expect(bodyKind(block)).toBe("questionsOnly");
    expect(bodyKind(`${block}\n\nMore context.`)).toBe("text");
    expect(bodyKind("<!-- only a marker -->\n")).toBe("empty");
    expect(bodyKind("")).toBe("empty");
  });
});
