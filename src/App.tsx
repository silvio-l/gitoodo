import { useEffect } from "react";

import { setUiTexts } from "./core/api";
import { CrashGuard } from "./ui/CrashGuard";
import { useLanguage } from "./i18n";
import { nativeTexts } from "./shell/nativeTexts";
import { AnsweredProvider } from "./state/answered";
import { ListPrefsProvider } from "./state/listPrefs";
import { FeedbackProvider } from "./views/feedback/FeedbackDialog";
import { HelpCenterProvider } from "./views/help/HelpCenter";
import { TourProvider } from "./views/tour/Tour";
import { ShortcutSheetProvider } from "./views/shortcuts/ShortcutSheet";
import { baseView, RouterProvider, useRouter, type View } from "./state/router";
import { SupportProvider } from "./state/support";
import { SyncProvider } from "./state/sync";
import { useUiCalmReport } from "./state/uiCalm";
import { ChatView } from "./views/dashboard/ChatView";
import { DashboardEntry } from "./views/dashboard/OrchestratorView";
import { DetailView } from "./views/detail/DetailView";
import { OnboardingGate } from "./views/onboarding/OnboardingGate";
import { QuitHost } from "./views/quit/QuitDialog";
import { RepoRemoveHost } from "./views/repoRemove/RepoRemoveDialog";
import { QuestionsView } from "./views/questions/QuestionsView";
import { RepoSettingsScreen } from "./views/repoSettings/RepoSettingsView";
import { SettingsView } from "./views/settings/SettingsView";
import { Shell } from "./views/shell/Shell";
import { HomeScreen, RepoScreen, ReposScreen } from "./views/shell/workspaceViews";
import { ReleaseAssignProvider } from "./views/dashboard/ReleaseAssign";
import { PaletteProvider } from "./views/palette/Palette";
import { RepoWorkspaceProvider } from "./views/sidebar/workspace";
import { RepoWorkToast } from "./state/repoWork";
import { SetupCheckNotice } from "./views/settings/SetupCheckNotice";
import { ReplaceTokenHost } from "./views/settings/ReplaceTokenDialog";

/** The question detail is no view of its own: it opens as a sheet over one of these (#478). */
const VIEWS: Readonly<Record<Exclude<View, "detail">, () => React.JSX.Element>> = {
  home: HomeScreen,
  questions: QuestionsView,
  dashboard: DashboardEntry,
  chat: ChatView,
  settings: SettingsView,
  repos: ReposScreen,
  repo: RepoScreen,
  repoSettings: RepoSettingsScreen,
};

/**
 * The view under the detail sheet (#478): the one the question was opened from stays mounted, with
 * its scroll position and state, while the shell lays the detail over it.
 */
function CurrentView() {
  const router = useRouter();
  const { view } = baseView(router);
  const Component = VIEWS[view === "detail" ? "questions" : view];
  // A view that fails while drawing shows a note, the shell stays usable; another view retries.
  return (
    <CrashGuard resetKey={view}>
      <Component />
    </CrashGuard>
  );
}

/** Pushes the native texts of the current language to the tray and the menu bar. */
function pushNativeTexts(): void {
  setUiTexts(nativeTexts()).catch(() => {
    // Logged by the api layer; the tray keeps its previous language.
  });
}

export function App() {
  // Texts are resolved during render: a language change re-renders the whole tree.
  const language = useLanguage();
  // The tray follows the window language, at start and on every switch.
  useEffect(pushNativeTexts, [language]);
  // The native rating request waits while onboarding, setup or an error is on screen (#712).
  useUiCalmReport();
  return (
    <SyncProvider>
      <QuitHost />
      <RepoWorkToast />
      <SetupCheckNotice />
      <ReplaceTokenHost />
      <OnboardingGate>
        {(start) => (
          <RouterProvider start={start}>
            <RepoRemoveHost />
            <SupportProvider>
              <AnsweredProvider>
                <ListPrefsProvider>
                  <FeedbackProvider>
                    <ShortcutSheetProvider>
                      <HelpCenterProvider>
                        <TourProvider>
                          <RepoWorkspaceProvider>
                            <ReleaseAssignProvider>
                              <PaletteProvider>
                                <Shell
                                  detail={
                                    <CrashGuard>
                                      <DetailView />
                                    </CrashGuard>
                                  }
                                >
                                  <CurrentView />
                                </Shell>
                              </PaletteProvider>
                            </ReleaseAssignProvider>
                          </RepoWorkspaceProvider>
                        </TourProvider>
                      </HelpCenterProvider>
                    </ShortcutSheetProvider>
                  </FeedbackProvider>
                </ListPrefsProvider>
              </AnsweredProvider>
            </SupportProvider>
          </RouterProvider>
        )}
      </OnboardingGate>
    </SyncProvider>
  );
}
