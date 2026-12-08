import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { CrashGuard } from "./ui/CrashGuard";
import { installContextMenuGuard } from "./core/contextMenu";
import { installErrorHandlers } from "./core/log";
import { getSettings, systemLanguages } from "./core/api";
import { lang, setLanguage, setSystemLanguages } from "./i18n";
import { installTestAccess } from "./core/testAccess";
import { installPlatform } from "./platform/install";
import { installFocusReveal } from "./ui/focusReveal";
import { installPageTabWrap } from "./ui/modalDialog";
import { insideTauri } from "./platform/tauri";
import { installModality } from "./ui/modality";
import { setSingleKeyShortcuts } from "./ui/shortcuts";
import { setAppearance } from "./ui/theme";
import { setTerminalScreenReader } from "./views/dashboard/terminalReader";
import { installTextSizeKeys } from "./ui/textSize";
import { setFirstWeekday } from "./ui/weekStart";
import { guessMac } from "./views/help/variant";
import "./ui/tokens.css";

// Before anything talks to the core: picks the Tauri adapter, or the browser demo outside the shell.
await installPlatform();
installErrorHandlers();
installModality();
installTextSizeKeys(guessMac);
installFocusReveal();
if (insideTauri()) {
  installPageTabWrap();
}
if (import.meta.env.PROD) {
  installContextMenuGuard();
}
document.documentElement.lang = lang;
// A screen-reader pass of the test build (`GITOODO_TEST_REAL_ROLES=1`) keeps the page's own roles:
// the mirror writes test ids into `aria-roledescription`, which VoiceOver speaks as the role.
if (
  document.documentElement.dataset["realRoles"] !== "1" &&
  (import.meta.env["VITE_TEST_ACCESS"] === "1" ||
    document.documentElement.dataset["automation"] === "1")
) {
  installTestAccess();
}
if (import.meta.env["VITE_TEST_ACCESS"] === "1" && import.meta.env.VITE_TEST_PERFORMANCE === "1") {
  const { installTestPerformance } = await import("./core/testPerformance");
  installTestPerformance();
}

// The shell already set the native window theme, so the first paint is right; this pins the
// stored choice on <html> as well. Without the shell (plain browser) the system theme stays.
// The language starts from its localStorage mirror; the stored setting wins once it arrives,
// so a restored or copied profile does not wait for the settings to open (#337).
// The system's languages for "System" (#1121): the webview reports the app's chosen language.
systemLanguages().then(setSystemLanguages, () => undefined);
getSettings().then(
  (settings) => {
    setAppearance(settings);
    setLanguage(settings.language);
    setSingleKeyShortcuts(settings.single_key_shortcuts);
    setTerminalScreenReader(settings.terminal_screen_reader);
    setFirstWeekday(settings.first_weekday);
  },
  () => undefined,
);

const root = document.getElementById("root");
if (root === null) {
  throw new Error("missing #root element");
}
createRoot(root).render(
  <StrictMode>
    <CrashGuard>
      <App />
    </CrashGuard>
  </StrictMode>,
);
