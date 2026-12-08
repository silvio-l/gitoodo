// Entry of the phone web app (mobile.html), served by the desktop's phone access (#1687) and
// embedded in the native phone app (src-mobile, #1894).

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import "../ui/tokens.css";
import "./mobile.css";
import { MobileApp } from "./MobileApp";
import type { Platform } from "./platform";
import { lang } from "./texts";

const root = document.documentElement;
root.lang = lang;
root.dir = lang === "ar" ? "rtl" : "ltr";

// Follows the phone's appearance; the tokens switch on `data-theme`.
const dark = window.matchMedia("(prefers-color-scheme: dark)");
const applyTheme = () => {
  root.dataset["theme"] = dark.matches ? "dark" : "light";
};
applyTheme();
dark.addEventListener("change", applyTheme);

// The Android app draws under the system bars, but its WebView reports no safe-area inset: the
// app tells their heights here (MainActivity.kt) and pushes later changes itself.
const insets = (window as { GitoodoInsets?: { top(): number; bottom(): number } }).GitoodoInsets;
if (insets !== undefined) {
  root.style.setProperty("--m-system-top", `${String(insets.top())}px`);
  root.style.setProperty("--m-system-bottom", `${String(insets.bottom())}px`);
}

async function choosePlatform(): Promise<Platform> {
  if (import.meta.env.MODE !== "mobile-app") {
    const { webPlatform } = await import("./webPlatform");
    return webPlatform();
  }
  const { appPlatform, tauriBridge } = await import("./appPlatform");
  return appPlatform(await tauriBridge());
}

const platform = await choosePlatform();
// A pairing the store cannot read counts as none: the page offers to pair again.
const initial = await platform.restore().catch(() => null);

const container = document.getElementById("root");
if (container !== null) {
  createRoot(container).render(
    <StrictMode>
      <MobileApp platform={platform} initial={initial} />
    </StrictMode>,
  );
}
