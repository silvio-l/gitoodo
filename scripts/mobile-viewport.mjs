// Run with npm ci, CHROME (browser executable) and PUPPETEER_CORE (package path).
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createServer } from "vite";

const puppeteer = createRequire(import.meta.url)(process.env.PUPPETEER_CORE);
const server = await createServer({ server: { port: 0, host: "127.0.0.1" } });
await server.listen();
try {
  const browser = await puppeteer.launch({ executablePath: process.env.CHROME });
  try {
    const page = await browser.newPage();
    await page.setUserAgent("Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 Mobile Safari/604.1");
    await page.evaluateOnNewDocument(() => {
      Object.defineProperty(navigator, "languages", { value: ["de-DE"] });
      localStorage.setItem(
        "gitoodo.mobile.v1",
        JSON.stringify({
          host: "Arbeitsrechner-im-Heimnetz.local",
          device: "test",
          key: "A".repeat(43),
        }),
      );
    });
    for (const width of [320, 393]) {
      await page.setViewport({ width, height: 852, isMobile: true, hasTouch: true });
      await page.goto(new URL("mobile.html", server.resolvedUrls.local[0]).href);
      await page.waitForSelector('[data-testid="mobile-refresh"]');
      const steps = await page.$eval(
        '[data-testid="mobile-install-steps"]',
        (el) => el.textContent,
      );
      assert.match(steps, /Seitenmenü.*Mehr anzeigen.*Hinzufügen/);
      for (const zoom of [1, 2]) {
        const scrollWidth = await page.evaluate((scale) => {
          document.body.style.zoom = String(scale);
          return document.documentElement.scrollWidth;
        }, zoom);
        assert.ok(scrollWidth <= width, `${width}px at ${zoom}× zoom scrolls to ${scrollWidth}px`);
      }
    }
    const standalone = await browser.newPage();
    await standalone.evaluateOnNewDocument(() => {
      Object.defineProperty(navigator, "languages", { value: ["en"] });
      Object.defineProperty(navigator, "standalone", { value: true });
    });
    // A home-screen launch on iOS starts without the Safari tab's local storage.
    await standalone.evaluateOnNewDocument(() => localStorage.clear());
    const url = new URL("mobile.html", server.resolvedUrls.local[0]);
    await standalone.goto(url.href);
    const input = await standalone.waitForSelector('[data-testid="mobile-code-input"]');
    url.hash =
      "pair=" + Buffer.from(JSON.stringify({ v: 3, k: "k", t: "t", x: 1 })).toString("base64url");
    await input.type(url.href);
    await standalone.click('[data-testid="mobile-code-pair"]');
    // The home-screen app explains a code it could not use right at the field (#2218).
    const error = await standalone.waitForSelector('[data-testid="mobile-code-problem"]');
    assert.match(await error.evaluate((el) => el.textContent), /expired.*full address/i);
    assert.equal(await standalone.evaluate(() => location.hash), "");
  } finally {
    await browser.close();
  }
} finally {
  await server.close();
}
