import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { SITE_COPY } from "./copy/index";
import { renderNotFoundPages, renderPages } from "./pages";
import { INSTALL_COMMANDS, PREVIEW_NOTICE, PUBLISHER_NAME, REPO_URL } from "./render";
import { THEME_SCRIPT, THEME_SCRIPT_HASH } from "./themeHead";

const pages = renderPages(() => null);

describe("rendered landing pages", () => {
  it("renders one page per language, English at the root", () => {
    const landing = pages.filter((p) => !p.path.includes("privacy/"));
    expect(landing.map((p) => p.path).sort()).toEqual(
      [
        "ar/index.html",
        "de/index.html",
        "es/index.html",
        "hi/index.html",
        "index.html",
        "zh-Hans/index.html",
      ].sort(),
    );
  });

  it.each(pages)("$path: every interactive element and landmark has a test id", ({ html }) => {
    const tags =
      /<(a|button|summary|details|input|select|textarea|header|nav|main|footer|section|aside)\b[^>]*>/g;
    const missing = [...html.matchAll(tags)]
      .map((m) => m[0])
      .filter((tag) => !tag.includes("data-testid="));
    expect(missing).toEqual([]);
  });

  it.each(pages)("$path: test ids are unique", ({ html }) => {
    const ids = [...html.matchAll(/data-testid="([^"]+)"/g)].map((m) => m[1]);
    expect(ids.length).toBeGreaterThan(0);
    expect(ids.filter((id, i) => ids.indexOf(id) !== i)).toEqual([]);
  });

  it.each(pages)("$path: leaks no internal hosts or secrets", ({ html }) => {
    expect(html).not.toMatch(/192\.168\.|localhost|:3300|ghp_|github_pat_|glpat-/);
  });

  it("sets the writing direction per language", () => {
    for (const { path, html } of pages) {
      expect(/<html[^>]*\sdir="rtl"/.test(html)).toBe(path.startsWith("ar/"));
    }
  });
});

describe("website privacy and analytics", () => {
  const byPath = (path: string): string => pages.find((p) => p.path === path)?.html ?? "";
  const privacyPages = pages.filter((p) => p.path.endsWith("privacy/index.html"));

  it("renders a privacy page per language", () => {
    expect(privacyPages.map((p) => p.path).sort()).toEqual(
      [
        "ar/privacy/index.html",
        "de/privacy/index.html",
        "es/privacy/index.html",
        "hi/privacy/index.html",
        "privacy/index.html",
        "zh-Hans/privacy/index.html",
      ].sort(),
    );
  });

  it.each(privacyPages)("$path: names Matomo, retention and embeds the opt-out", ({ html }) => {
    expect(html).toContain("matomo.silvio-und-maik.de");
    expect(html).toContain("180");
    expect(html).toContain('id="matomo-opt-out"');
    expect(html).toContain("module=CoreAdminHome&amp;action=optOutJS&amp;divId=matomo-opt-out");
    expect(html).toContain('data-page="privacy"');
  });

  it("asks Matomo for the opt-out in the page language", () => {
    expect(byPath("de/privacy/index.html")).toContain("language=de");
    expect(byPath("privacy/index.html")).toContain("language=en");
    expect(byPath("zh-Hans/privacy/index.html")).toContain("language=zh-cn");
  });

  it.each(pages)("$path: CSP allows Matomo only for script, connect and img", ({ html }) => {
    const csp = /http-equiv="Content-Security-Policy" content="([^"]+)"/.exec(html)?.[1] ?? "";
    const m = "https://matomo.silvio-und-maik.de";
    // Matomo plus the hash of the one inline script that applies the stored theme.
    expect(csp).toContain(`script-src 'self' ${THEME_SCRIPT_HASH} ${m}`);
    // Matomo plus the contact relay; the page asks GitHub for nothing (site/releases.json).
    expect(csp).toContain(`connect-src ${m} https://relay.silvio-und-maik.de`);
    expect(csp).not.toContain("api.github.com");
    expect(csp).toContain(`img-src 'self' ${m}`);
    expect(csp).toContain("default-src 'self'");
    expect(csp).not.toContain("unsafe-inline");
  });

  it.each(pages)("$path: the only inline script is the hashed theme script", ({ html }) => {
    // JSON-LD is a data block the browser never runs, so the CSP's hashes do not cover it.
    const inline = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/g)]
      .filter((m) => !(m[1] ?? "").includes("src="))
      .filter((m) => !(m[1] ?? "").includes('type="application/ld+json"'))
      .map((m) => m[2]);
    expect(inline).toEqual([THEME_SCRIPT]);
    expect(html.indexOf(THEME_SCRIPT)).toBeLessThan(html.indexOf('rel="stylesheet"'));
    expect(html).not.toContain("_paq");
  });

  it("links the footer to the website's privacy page and the app's privacy document", () => {
    const de = byPath("de/index.html");
    expect(de).toContain('href="../de/privacy/" data-testid="landing-footer-privacy"');
    expect(de).toContain("docs/privacy.md");
    expect(byPath("index.html")).toContain('href="privacy/" data-testid="landing-footer-privacy"');
  });

  it("states the truth about telemetry: app usage statistics on by default, anonymous, switchable off", () => {
    const de = byPath("de/index.html");
    expect(de).not.toContain("keine Telemetrie");
    expect(de).toContain(
      "Die App sendet eine anonyme Nutzungsstatistik an unseren eigenen Server in der EU: an ab Werk",
    );
    expect(de).toContain("jederzeit abschaltbar");
    expect(de).not.toContain("Einwilligung.");
    expect(byPath("index.html")).not.toContain("sends no telemetry");
    expect(byPath("index.html")).toContain(
      "on by default, no cookies, never with repo names, contents or tokens, and switchable off at any time",
    );
    expect(byPath("index.html")).not.toContain("only with your consent");
    // No reassurance section of its own: the facts sit in the FAQ (site/TASTE.md).
    expect(de).not.toContain('data-testid="landing-privacy"');
  });

  it("marks CTAs, support and language links for the click events", () => {
    const en = byPath("index.html");
    for (const name of ["hero:github", "hero:share", "final:github", "final:share"]) {
      expect(en).toContain(`data-track="cta" data-track-name="${name}"`);
    }
    expect(en).toContain('data-track="support" data-track-name="github"');
    expect(en).toContain('data-track="language" data-track-name="de"');
  });
});

describe("no placeholders, only shipped claims", () => {
  it.each(pages)("$path: contains no placeholder marker in any language", ({ html }) => {
    expect(html).not.toMatch(/data-placeholder|class="placeholder"/);
    expect(html).not.toMatch(/placeholder|Platzhalter|Marcador|प्लेसहोल्डर|نص مؤقت|占位/i);
  });

  it.each(pages)("$path: promises nothing that is not shipped (no 'coming later')", ({ html }) => {
    expect(html).not.toMatch(/coming later|folgt später|más adelante|बाद में आएगा|稍后推出|لاحقًا/);
  });

  it("keeps building from source as a folded developer fallback", () => {
    for (const { path, html } of pages.filter((p) => !p.path.includes("privacy/"))) {
      expect(html, path).toContain('<details class="final__dev" data-testid="landing-final-dev">');
      expect(html, path).toContain('data-testid="landing-final-build"');
      expect(html, path).toContain("bash scripts/build-sidecar.sh");
      expect(html, path).toContain("#build-from-source");
    }
  });

  it("names the chat agent by the setting, not by one tool", () => {
    for (const { path, html } of pages) {
      expect(html, path).not.toMatch(/own Claude Code session|Claude-Code-Sitzung/);
    }
  });
});

describe("hero video per language", () => {
  const variant = (lang: string) => ({
    mp4: `gitoodo-flow.${lang}.mp4`,
    webm: null,
    poster: `gitoodo-flow.${lang}.jpg`,
    vtt: `gitoodo-flow.${lang}.vtt`,
    width: 1280,
    height: 800,
  });
  const withVideo = renderPages(() => null, {
    video: { ...variant("x"), vtt: null, byLang: { de: variant("de") } },
    ogImage: false,
  });
  const html = (path: string): string => withVideo.find((p) => p.path === path)?.html ?? "";

  it("uses the page language's files, poster preload and text track", () => {
    const de = html("de/index.html");
    expect(de).toContain('src="../video/gitoodo-flow.de.mp4"');
    expect(de).toContain('poster="../video/gitoodo-flow.de.jpg"');
    // The poster is no longer the largest paint: the hero shows captures (see "hero stack").
    expect(de).not.toContain('<link rel="preload" as="image" href="../video/');
    expect(de).toContain(
      '<track kind="descriptions" srclang="de" src="../video/gitoodo-flow.de.vtt"',
    );
  });

  it("never shows an empty frame: poster capture under the video, nothing preloaded, MP4 first", () => {
    const de = renderPages(() => null, {
      video: { ...variant("de"), webm: "gitoodo-flow.de.webm" },
      ogImage: false,
    }).find((p) => p.path === "de/index.html")?.html;
    expect(de).toContain(
      '<img class="video__poster" src="../video/gitoodo-flow.de.jpg" alt="" width="1280" height="800" loading="lazy"',
    );
    expect(de).toContain('preload="none"');
    expect(de).not.toContain('preload="metadata"');
    expect(de).toMatch(
      /<source src="\.\.\/video\/gitoodo-flow\.de\.mp4" type="video\/mp4"><source src="\.\.\/video\/gitoodo-flow\.de\.webm" type="video\/webm">/,
    );
  });

  it("falls back to the English files without a track of its own", () => {
    const es = html("es/index.html");
    expect(es).toContain('src="../video/gitoodo-flow.x.mp4"');
    expect(es).not.toContain("<track");
  });
});

describe("hero stack", () => {
  const size = (file: string) =>
    file.includes("wide-02-dashboard") || file.includes("03-question-card")
      ? { width: 2400, height: 1520 }
      : null;
  const withShots = renderPages(size);
  const html = (path: string): string => withShots.find((p) => p.path === path)?.html ?? "";

  it("lays the real question card over the real board and preloads the board", () => {
    const de = html("de/index.html");
    expect(de).toContain('data-testid="landing-hero-stack"');
    expect(de).toContain(
      '<figure class="stack__back"><picture class="shot"><img src="../shots/de-dark-wide-02-dashboard.png"',
    );
    expect(de).toContain(
      '<figure class="stack__front"><picture class="shot"><img src="../shots/de-dark-03-question-card.png"',
    );
    expect(de).toContain(
      '<link rel="preload" as="image" href="../shots/de-dark-wide-02-dashboard.png" fetchpriority="high">',
    );
  });

  it("offers WebP renderings with a srcset and preloads the matching one", () => {
    const webp = renderPages((file) =>
      file === "de-dark-wide-02-dashboard.png"
        ? {
            width: 2400,
            height: 1520,
            webp: [
              { file: "de-dark-wide-02-dashboard.1200w.webp", width: 1200 },
              { file: "de-dark-wide-02-dashboard.webp", width: 2400 },
            ],
          }
        : null,
    );
    const de = webp.find((p) => p.path === "de/index.html")?.html ?? "";
    const srcset =
      "../shots/de-dark-wide-02-dashboard.1200w.webp 1200w, ../shots/de-dark-wide-02-dashboard.webp 2400w";
    expect(de).toContain(
      `<picture class="shot"><source type="image/webp" srcset="${srcset}" sizes="(min-width: 1200px) 1152px, 100vw"><img src="../shots/de-dark-wide-02-dashboard.png"`,
    );
    expect(de).toContain(
      `<link rel="preload" as="image" type="image/webp" imagesrcset="${srcset}" imagesizes="(min-width: 1200px) 1152px, 100vw" fetchpriority="high">`,
    );
  });

  it("leaves the stack out without captures", () => {
    expect(pages.find((p) => p.path === "de/index.html")?.html).not.toContain("landing-hero-stack");
  });

  it("shows the overview tab right after the flow, with its wide capture, in every language", () => {
    const wide = renderPages(() => ({ width: 2400, height: 1520 }));
    for (const { path, html: page } of wide.filter((p) => !p.path.includes("privacy/"))) {
      const tabs = [...page.matchAll(/data-testid="landing-showcase-tab-([a-z]+)"/g)].map(
        (m) => m[1],
      );
      expect(tabs, path).toEqual(["overview", "chat", "board", "release", "questions", "steer"]);
      expect(page, path).toMatch(
        /<img src="(\.\.\/)?shots\/[a-zA-Z-]+-dark-wide-15-overview\.png" width="2400" height="1520" alt="[^"]+" loading="lazy"/,
      );
    }
  });

  it("moves the showcase into its own section after the hero", () => {
    const de = html("de/index.html");
    expect(de.indexOf('data-testid="landing-showcase"')).toBeGreaterThan(
      de.indexOf('data-testid="landing-hero"'),
    );
  });
});

describe("download call to action", () => {
  const release = {
    version: "0.2.0",
    page: "https://github.com/silvio-l/gitoodo/releases/tag/v0.2.0",
    mac: {
      url: "https://github.com/silvio-l/gitoodo/releases/download/v0.2.0/Gitoodo-0.2.0-macos-arm64.dmg",
      size: 14_200_000,
      sha256: "a".repeat(64),
      signed: true,
    },
    windows: {
      url: "https://github.com/silvio-l/gitoodo/releases/download/v0.2.0/Gitoodo-0.2.0-windows-x64-setup.exe",
      size: 9_800_000,
      sha256: "b".repeat(64),
      signed: true,
    },
  };
  const released = renderPages(() => null, { video: null, ogImage: false, release });
  const unsignedRelease = { ...release, windows: { ...release.windows, signed: false } };
  const unsigned = renderPages(() => null, {
    video: null,
    ogImage: false,
    release: unsignedRelease,
  });
  const html = (list: typeof pages, path: string): string =>
    list.find((p) => p.path === path)?.html ?? "";

  it("without a release (local preview only) says so and never offers a dead download", () => {
    const de = html(pages, "de/index.html");
    expect(de).toContain('data-testid="landing-hero-preview"');
    expect(de).toContain(PREVIEW_NOTICE);
    expect(de).not.toContain("data-offer");
    expect(de).not.toContain("data-install");
    expect(de).not.toMatch(/releases\/download\//);
    // The old "coming soon" is gone from every language.
    for (const { path, html: page } of [...pages, ...released]) {
      expect(page, path).not.toMatch(/coming soon|muy pronto|जल्द आ रहा|قريبًا|即将推出/);
      expect(page, path).not.toContain("cta__soon");
    }
  });

  it("with a release never shows the preview notice", () => {
    for (const { path, html: page } of released) {
      expect(page, path).not.toContain(PREVIEW_NOTICE);
    }
  });

  it("offers one installer button per system with version and size; GitHub is a quiet link", () => {
    const de = html(released, "de/index.html");
    expect(de).toContain(`href="${release.mac.url}" data-track="cta" data-track-name="hero:mac"`);
    expect(de).toContain(
      `href="${release.windows.url}" data-track="cta" data-track-name="hero:windows"`,
    );
    expect(de).toContain("Für macOS herunterladen");
    expect(de).toContain("Für Windows herunterladen");
    expect(de).toContain("Version 0.2.0 · 14 MB");
    expect(de).toContain("Version 0.2.0 · 9,8 MB");
    expect(de).toContain(`href="${release.page}" data-track="cta" data-track-name="hero:other"`);
    expect(de).toMatch(/<a class="cta__source" href="https:\/\/github\.com\/silvio-l\/gitoodo"/);
    expect(de).not.toMatch(/class="button[^"]*"[^>]*data-testid="landing-hero-github"/);
    expect(de).toContain("a".repeat(64));
  });

  it("fills only the hero's installer buttons and its share link with the brand magenta", () => {
    const brand = [
      ...html(released, "de/index.html").matchAll(
        /<a class="([^"]*button--brand[^"]*)"[^>]*data-testid="([^"]+)"/g,
      ),
    ].map((m) => m[2] ?? "");
    expect(brand.sort()).toEqual([
      "landing-hero-mac",
      "landing-hero-share",
      "landing-hero-windows",
    ]);
  });

  it("puts the one-line install for both systems in the hero, left to right, with copy buttons", () => {
    for (const path of ["de/index.html", "index.html", "ar/index.html"]) {
      const page = html(released, path);
      const hero = /<section class="hero"[\s\S]*?<\/section>/.exec(page)?.[0] ?? "";
      expect(hero, path).toContain(
        `<pre dir="ltr" translate="no" tabindex="0" data-install-command`,
      );
      expect(hero, path).toContain(INSTALL_COMMANDS.mac);
      expect(hero, path).toContain(INSTALL_COMMANDS.windows);
      expect(hero, path).toMatch(/class="install__copy" hidden data-copy="curl /);
      expect(hero, path).toContain('role="status" aria-live="polite" data-copy-status');
      expect(hero, path).toContain('data-track="install" data-track-name="hero:mac"');
      // Tabs only with JavaScript; without it both commands show.
      expect(hero, path).toContain('role="tablist"');
      expect(hero, path).toMatch(/role="tablist" aria-label="[^"]+" hidden/);
    }
    expect(html(released, "de/index.html")).toContain(
      'href="../docs/de/getting-started/#installieren" data-install-docs',
    );
    expect(html(released, "index.html")).toContain(
      'href="docs/getting-started/#install" data-install-docs',
    );
    expect(html(released, "es/index.html")).toContain(
      'href="../docs/es/getting-started/#install" data-install-docs',
    );
  });

  it("with a signed Windows installer shows the PowerShell line and no SmartScreen hint", () => {
    for (const { path, html: page } of released) {
      if (!page.includes('data-testid="landing-hero-install"')) continue;
      expect(page, path).toContain(INSTALL_COMMANDS.windows);
      expect(page, path).not.toContain("cta__hint");
      expect(page, path).not.toContain("install__unsigned");
    }
  });

  it("with the MSIX says next to the Windows download what Settings → Apps leaves behind", () => {
    const msix = renderPages(() => null, {
      video: null,
      ogImage: false,
      release: {
        ...release,
        windows: {
          ...release.windows,
          url: "https://github.com/silvio-l/gitoodo/releases/download/v0.2.0/Gitoodo-0.2.0-windows-x64.msix",
        },
      },
    });
    for (const { path, html: page } of msix) {
      if (!page.includes('data-testid="landing-hero-cta"')) continue;
      expect(page, path).toContain('data-testid="landing-hero-windows-remove"');
      expect(page, path).toContain('data-testid="landing-final-windows-remove"');
    }
    // The setup removes its background task itself: no such hint.
    for (const { path, html: page } of released) {
      expect(page, path).not.toContain("windows-remove");
    }
  });

  it("with an unsigned Windows installer hides the PowerShell line and says how to get past SmartScreen", () => {
    const hints: Record<string, string> = {
      "index.html": "“More info”, then “Run anyway”",
      "de/index.html": "„Weitere Informationen“ und dann „Trotzdem ausführen“",
      "es/index.html": "«Más información» y luego «Ejecutar de todas formas»",
      "hi/index.html": "“अधिक जानकारी” चुनें, फिर “फिर भी चलाएँ”",
      "ar/index.html": "«مزيد من المعلومات» ثم «تشغيل على أي حال»",
      "zh-Hans/index.html": "“更多信息”，再点击“仍要运行”",
    };
    for (const [path, hint] of Object.entries(hints)) {
      const page = html(unsigned, path);
      expect(page, path).toContain(hint);
      // Next to both Windows downloads (hero and download section), never next to macOS.
      expect(page, path).toContain('data-testid="landing-hero-windows-unsigned"');
      expect(page, path).toContain('data-testid="landing-final-windows-unsigned"');
      const macOffers = page.match(/<div class="cta__offer cta__offer--mac"[^]*?<\/div>/g) ?? [];
      expect(macOffers.length, path).toBe(2);
      for (const offer of macOffers) expect(offer, path).not.toContain("cta__hint");
      // The one-liner that install.ps1 would refuse is not offered; macOS keeps its command.
      expect(page, path).not.toContain(INSTALL_COMMANDS.windows);
      expect(page, path).toContain(INSTALL_COMMANDS.mac);
      expect(page, path).toContain('data-testid="landing-hero-install-windows-unsigned"');
      expect(page, path).toContain('data-install-tab="windows"');
    }
  });

  it("names the same commands as the install scripts it serves", () => {
    const read = (file: string): string =>
      readFileSync(new URL(`../../scripts/${file}`, import.meta.url), "utf8");
    expect(read("install.sh")).toContain(INSTALL_COMMANDS.mac);
    expect(read("install.ps1")).toContain(INSTALL_COMMANDS.windows);
  });

  it("drops the builds comparison and asks about the stores in the FAQ", () => {
    const de = html(pages, "de/index.html");
    expect(de).not.toContain('id="compare"');
    expect(de).toContain("Gibt es Gitoodo im App Store");
  });
});

describe("contact widget markup", () => {
  it.each(pages)("$path: mounts the launcher, the panel and the honeypot", ({ html }) => {
    expect(html).toContain('data-relay="https://relay.silvio-und-maik.de/v1/feedback"');
    expect(html).toContain('data-sender="gitoodo-web-test"');
    expect(html).toMatch(
      /<button type="button" class="contact__launcher" hidden aria-label="[^"]+"/,
    );
    expect(html).toContain('<dialog id="contact-panel"');
    expect(html).toContain('role="status" aria-live="polite"');
    expect(html).toContain('name="website" type="text" tabindex="-1"');
    expect(html).toContain("mailto:kontakt@silvio-und-maik.de");
  });

  it.each(pages)(
    "$path: offers the mail without JavaScript in the footer, not floating",
    ({ html }) => {
      const footer = html.slice(html.indexOf('<footer class="footer"'), html.indexOf("</footer>"));
      expect(footer).toMatch(/<noscript><p class="contact__nojs"[^>]*>[^<]+<a href="mailto:/);
      const widget = html.slice(html.indexOf('<div class="contact" data-contact'));
      expect(widget).not.toContain("<noscript>");
    },
  );

  it("posts as the production sender only when the build says so", () => {
    const live = renderPages(() => null, {
      video: null,
      ogImage: false,
      relay: { url: "https://relay.silvio-und-maik.de/v1/feedback", sender: "gitoodo-web" },
    });
    expect(live.every((p) => p.html.includes('data-sender="gitoodo-web"'))).toBe(true);
  });

  it("explains the contact form on every privacy page", () => {
    for (const { path, html } of pages.filter((p) => p.path.includes("privacy/"))) {
      expect(html, path).toContain('id="contact"');
      expect(html, path).toContain("relay.silvio-und-maik.de");
      expect(html, path).toContain("gitoodo.site.contact.greeted");
    }
  });

  it("covers the phone app under the stable anchor the app stores link to", () => {
    const privacy = pages.filter((p) => p.path.includes("privacy/"));
    expect(privacy).toHaveLength(6);
    for (const { path, html } of privacy) {
      // `<site>/<lang>/privacy/#phone-app`: exactly one target, a titled section.
      expect(html.match(/ id="phone-app"/g), path).toHaveLength(1);
      expect(html, path).toContain(
        '<section class="legal__section" id="phone-app" aria-labelledby="privacy-phone-title"',
      );
      // The facts the store listings rely on, in every language.
      for (const fact of [
        "de.gitoodo.app.mobile",
        "ChaCha20-Poly1305",
        "seen.json",
        "gitoodo.mobile.notify",
        "Google ML Kit",
        "developers.google.com/ml-kit/android-data-disclosure",
        "15",
      ]) {
        expect(html, `${path}: ${fact}`).toContain(fact);
      }
      // Before the rights, so "Your rights" still closes the page.
      expect(html.indexOf('id="phone-app"'), path).toBeLessThan(
        html.indexOf('data-testid="privacy-rights"'),
      );
    }
  });
});

describe("language switcher in the header", () => {
  const byPath = (path: string): string => pages.find((p) => p.path === path)?.html ?? "";
  const switcher = (html: string): string =>
    /<details class="langs"[\s\S]*?<\/details>/.exec(html)?.[0] ?? "";

  it("is a details disclosure with real links on the home and privacy pages", () => {
    for (const path of [
      "index.html",
      "de/index.html",
      "privacy/index.html",
      "ar/privacy/index.html",
    ]) {
      const s = switcher(byPath(path));
      expect(s, path).toContain("<summary");
      expect([...s.matchAll(/<a href=/g)]).toHaveLength(6);
      expect([...s.matchAll(/aria-current="page"/g)]).toHaveLength(1);
    }
  });

  it("links the same page in each language, marked with hreflang and lang", () => {
    const home = switcher(byPath("de/index.html"));
    expect(home).toContain('href="../" hreflang="en" lang="en"');
    expect(home).toContain('href="../zh-Hans/" hreflang="zh-Hans" lang="zh-Hans"');
    expect(home).toMatch(/hreflang="de"[^>]*aria-current="page"/);
    expect(home).toContain('<span class="langs__code" translate="no">DE</span>');
    const privacy = switcher(byPath("privacy/index.html"));
    expect(privacy).toContain('href="../de/privacy/" hreflang="de"');
    expect(privacy).toContain('href="../privacy/" hreflang="en"');
    expect(switcher(byPath("index.html"))).toContain('href="./" hreflang="en"');
  });

  it("names each language in its own name", () => {
    const s = switcher(byPath("index.html"));
    for (const name of ["Deutsch", "English", "Español", "हिन्दी", "العربية", "中文（简体）"]) {
      expect(s).toContain(name);
    }
  });
});

describe("language hint on the English root page", () => {
  const byPath = (path: string): string => pages.find((p) => p.path === path)?.html ?? "";
  const template = (html: string): string =>
    /<template id="lang-hints">[\s\S]*?<\/template>/.exec(html)?.[0] ?? "";

  it("carries one inert hint per other language, only on the English page", () => {
    const hints = template(byPath("index.html"));
    expect([...hints.matchAll(/data-hint-lang="([^"]+)"/g)].map((m) => m[1])).toEqual([
      "de",
      "zh-Hans",
      "hi",
      "es",
      "ar",
    ]);
    for (const path of ["de/index.html", "ar/index.html", "privacy/index.html"]) {
      expect(byPath(path), path).not.toContain("lang-hints");
    }
  });

  it("writes each hint in its own language with one link to it", () => {
    const hints = template(byPath("index.html"));
    expect(hints).toContain('lang="de" dir="ltr"');
    expect(hints).toContain("Diese Seite gibt es auch auf Deutsch.");
    expect(hints).toContain('href="de/" hreflang="de"');
    expect(hints).toContain('aria-label="Hinweis schließen"');
    expect(hints).toContain('lang="ar" dir="rtl"');
    expect(hints).toContain('href="ar/" hreflang="ar"');
    const de = /<aside[^>]*data-hint-lang="de"[\s\S]*?<\/aside>/.exec(hints)?.[0] ?? "";
    expect([...de.matchAll(/<a /g)]).toHaveLength(1);
    expect(de).toContain("data-hint-dismiss");
  });
});

describe("header GitHub link", () => {
  it("is left out until the repository is public (VITE_REPO_PUBLIC)", () => {
    const closed = pages.find((p) => p.path === "index.html")?.html ?? "";
    expect(closed).not.toContain("landing-header-source");
    expect(closed).not.toContain("landing-menu-source");
    const open =
      renderPages(() => null, { video: null, ogImage: false, publicRepo: true }).find(
        (p) => p.path === "index.html",
      )?.html ?? "";
    expect(open).toContain('data-testid="landing-header-source"');
    expect(open).toContain('data-testid="landing-menu-source"');
  });
});

describe("pre-launch site", () => {
  const community = [
    { platform: "github" as const, url: REPO_URL },
    { platform: "issues" as const, url: `${REPO_URL}/issues` },
  ];
  const soon = renderPages(() => null, {
    video: null,
    ogImage: false,
    prelaunch: true,
    community,
    relay: { url: "https://relay.example/v1/feedback", sender: "gitoodo-web" },
  });
  const landing = soon.filter((p) => !p.path.includes("privacy/"));

  it("links the repository like the public-repo build: header, menu, footer, star", () => {
    const en = soon.find((p) => p.path === "index.html")?.html ?? "";
    const link = (testid: string): string =>
      new RegExp(`<a [^>]*href="([^"]*)"[^>]*data-testid="${testid}"`).exec(en)?.[1] ?? "";
    expect(link("landing-header-source")).toBe(REPO_URL);
    expect(link("landing-menu-source")).toBe(REPO_URL);
    expect(link("landing-footer-github")).toBe(REPO_URL);
    expect(link("landing-footer-issues")).toBe(`${REPO_URL}/issues`);
    expect(link("landing-support-star")).toBe(REPO_URL);
    expect(link("landing-hero-github")).toBe(REPO_URL);
    expect(link("landing-footer-changelog")).toContain(`${REPO_URL}/blob/`);
    expect(link("landing-footer-license")).toContain(`${REPO_URL}/blob/`);
    expect(link("landing-footer-skill")).toContain(`${REPO_URL}/blob/`);
    expect(en).toMatch(/data-testid="landing-header-source">[^<]*<svg[^]*?<\/svg>GitHub<\/a>/);
    // Building from source stays out until the code is on the default branch.
    expect(en).not.toContain("landing-final-build");
  });

  it.each(landing)("$path: says coming soon instead of offering a download", ({ path, html }) => {
    const lang = (path === "index.html" ? "en" : path.split("/")[0]) as keyof typeof SITE_COPY;
    const s = SITE_COPY[lang].soon;
    expect(html).toContain('data-release="soon"');
    expect(html).toContain('data-testid="landing-final-soon"');
    expect(html).toContain(`>${s.badge}</p>`);
    expect(html).toContain(`>${s.title}</h2>`);
    expect(html).toContain(s.notify);
    expect(html).toContain(`data-contact-message="${s.message}"`);
    expect(html).toContain('href="mailto:kontakt@silvio-und-maik.de?subject=');
    expect(html).toContain('data-testid="landing-hero-notify"');
    expect(html).toContain('data-testid="landing-final-notify"');
    expect(html).not.toContain(PREVIEW_NOTICE);
    expect(html).not.toContain("data-offer");
    expect(html).not.toContain("data-install");
    expect(html).not.toContain("git clone");
  });

  it("fills the coming-soon block in every language, each in its own words", () => {
    const texts = Object.values(SITE_COPY).map((c) => c.soon.text);
    expect(texts).toHaveLength(6);
    expect(new Set(texts).size).toBe(6);
    for (const c of Object.values(SITE_COPY)) {
      for (const value of Object.values(c.soon)) expect(value.trim()).not.toBe("");
    }
  });

  it("posts the contact form as the given sender and links the app's privacy policy", () => {
    const en = soon.find((p) => p.path === "index.html")?.html ?? "";
    expect(en).toContain('data-sender="gitoodo-web"');
    expect(en).toContain(
      `href="${REPO_URL}/blob/main/docs/privacy.md" data-testid="landing-footer-app-privacy"`,
    );
    const privacy = soon.find((p) => p.path === "de/privacy/index.html")?.html ?? "";
    expect(privacy).toContain(
      `href="${REPO_URL}/blob/main/docs/privacy.md" data-testid="privacy-app-link"`,
    );
  });
});

describe("structured data and social previews", () => {
  const jsonLd = (html: string): Record<string, unknown>[] =>
    [...html.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)].map(
      (m) => JSON.parse(m[1] ?? "null") as Record<string, unknown>,
    );
  const landing = pages.filter((p) => !p.path.includes("privacy/"));
  const release = {
    version: "0.2.0",
    page: "https://github.com/silvio-l/gitoodo/releases/tag/v0.2.0",
    mac: {
      url: "https://github.com/silvio-l/gitoodo/releases/download/v0.2.0/Gitoodo.dmg",
      size: 1,
      sha256: "a".repeat(64),
      signed: true,
    },
    windows: {
      url: "https://github.com/silvio-l/gitoodo/releases/download/v0.2.0/Gitoodo.msi",
      size: 1,
      sha256: "b".repeat(64),
      signed: true,
    },
  };

  it.each(landing)("$path: describes the app as a free SoftwareApplication", ({ path, html }) => {
    const [data, ...rest] = jsonLd(html);
    expect(rest).toEqual([]);
    const lang = /<html lang="([^"]+)"/.exec(html)?.[1] ?? "";
    expect(data).toMatchObject({
      "@context": "https://schema.org",
      "@type": "SoftwareApplication",
      name: "Gitoodo",
      applicationCategory: "DeveloperApplication",
      operatingSystem: "macOS, Windows",
      offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
      license: "https://github.com/silvio-l/gitoodo/blob/main/LICENSE",
      url: `https://gitoodo.com/${path.replace("index.html", "")}`,
      inLanguage: lang,
      image: "https://gitoodo.com/gitoodo-icon.png",
      publisher: { "@type": "Organization", name: PUBLISHER_NAME },
    });
    // Without a release there is nothing to name or download; never a rating.
    expect(data).not.toHaveProperty("softwareVersion");
    expect(data).not.toHaveProperty("downloadUrl");
    expect(html).not.toContain("aggregateRating");
  });

  it("names version and installers once a release exists", () => {
    const released = renderPages(() => null, { video: null, ogImage: false, release });
    const [data] = jsonLd(released.find((p) => p.path === "index.html")?.html ?? "");
    expect(data).toMatchObject({
      softwareVersion: "0.2.0",
      downloadUrl: [release.mac.url, release.windows.url],
    });
  });

  it("keeps the publisher the footer names", () => {
    const en = pages.find((p) => p.path === "index.html")?.html ?? "";
    expect(en).toContain(`· ${PUBLISHER_NAME}</p>`);
  });

  it("gives landing and privacy pages site name, locale and, with og.png, the image", () => {
    const withImage = renderPages(() => null, { video: null, ogImage: true });
    for (const path of ["de/index.html", "de/privacy/index.html"]) {
      const html = withImage.find((p) => p.path === path)?.html ?? "";
      expect(html, path).toContain('<meta property="og:site_name" content="Gitoodo">');
      expect(html, path).toContain('<meta property="og:locale" content="de_DE">');
      expect(html, path).toContain('<meta property="og:locale:alternate" content="en_US">');
      expect(html, path).not.toContain('<meta property="og:locale:alternate" content="de_DE">');
      expect(html, path).toContain(
        '<meta property="og:image" content="https://gitoodo.com/og.png">',
      );
      expect(html, path).toContain('<meta name="twitter:card" content="summary_large_image">');
    }
    const privacy = withImage.find((p) => p.path === "privacy/index.html")?.html ?? "";
    expect(privacy).toContain('<meta property="og:url" content="https://gitoodo.com/privacy/">');
    expect(pages.find((p) => p.path === "privacy/index.html")?.html).not.toContain("og:image");
  });
});

describe("pages for missing addresses", () => {
  const [notFound, english, ...rest] = renderNotFoundPages();
  const html = notFound?.html ?? "";

  it("renders /404.html and the /en/ redirect only", () => {
    expect([notFound?.path, english?.path, rest.length]).toEqual(["404.html", "en/index.html", 0]);
  });

  it("is not indexed and links every language's home and docs from the site root", () => {
    expect(html).toContain('<meta name="robots" content="noindex">');
    expect(html).toContain('data-page="notFound"');
    for (const [lang, folder] of [
      ["en", ""],
      ["de", "de/"],
      ["zh-Hans", "zh-Hans/"],
      ["hi", "hi/"],
      ["es", "es/"],
      ["ar", "ar/"],
    ] as const) {
      expect(html).toContain(
        `href="/${folder}" hreflang="${lang}" data-testid="notfound-home-${lang}"`,
      );
      expect(html).toContain(
        `href="/docs/${folder}" hreflang="${lang}" data-testid="notfound-docs-${lang}"`,
      );
    }
    // Served at any depth: no relative link.
    const hrefs = [...html.matchAll(/\s(?:href|src)="([^"]*)"/g)].map((m) => m[1] ?? "");
    expect(hrefs.filter((h) => !/^(?:\/|#|https:|mailto:)/.test(h))).toEqual([]);
  });

  it("has the landing page's header and footer, test ids and no script but the theme", () => {
    expect(html).toContain('data-testid="notfound-logo"');
    expect(html).toContain('data-testid="landing-footer"');
    const tags = [
      ...html.matchAll(/<(a|button|summary|details|input|header|nav|main|footer)\b[^>]*>/g),
    ];
    expect(tags.map((m) => m[0]).filter((t) => !t.includes("data-testid="))).toEqual([]);
    const inline = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/g)].map((m) => m[2]);
    expect(inline).toEqual([THEME_SCRIPT]);
    expect(html).toContain(`script-src ${THEME_SCRIPT_HASH};`);
  });

  it("sends /en/ to the root page with the root as canonical", () => {
    expect(english?.html).toContain('<meta http-equiv="refresh" content="0; url=../">');
    expect(english?.html).toContain('<link rel="canonical" href="https://gitoodo.com/">');
    expect(english?.html).toContain('<meta name="robots" content="noindex">');
  });
});
