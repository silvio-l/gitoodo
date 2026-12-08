// The start page, repo list and repo page wired into the shell (#492): router, shared workspace and
// the size class decide what each gets. Pulls open in the browser through the core, as on the
// board; nothing here touches the network.

import { useEffect, useRef, useState } from "react";
import { backTarget, useRouter } from "../../state/router";
import { layoutOf } from "../../shell/sizeClass";
import { focusLost } from "../../ui/focusRescue";
import { Icon } from "../../ui/Icon";
import { OverviewView } from "../overview/OverviewView";
import { RepoView } from "../overview/RepoView";
import { RepoSidebar } from "../sidebar/RepoSidebar";
import { useWorkspace } from "../sidebar/workspace";
import { useShellLayout } from "./layout";
import { tabLabel } from "./tabLabel";
import "./workspaceViews.css";

/** Where the sidebar shows the repos (expanded, wide), no page has to. */
function useSidebarShown(): boolean {
  const { sizeClass } = useShellLayout();
  return layoutOf(sizeClass).nav === "sidebar";
}

/**
 * The repository page was opened from the overview's "Repositories" button: back on the overview,
 * that button takes the focus again instead of the page (#1158).
 */
let reposFromOverview = false;

/** The start page: the overview's figures, opened at the start and by the wordmark. */
export function HomeScreen() {
  const workspace = useWorkspace();
  const { openRepos, openSettings, showBoard } = useRouter();
  const sidebar = useSidebarShown();
  useEffect(() => {
    if (!reposFromOverview) return;
    reposFromOverview = false;
    if (focusLost(document.activeElement, document.body)) {
      document.querySelector<HTMLElement>('[data-testid="overview-repos"]')?.focus();
    }
  }, []);
  return (
    <OverviewView
      workspace={workspace}
      onShowBoard={showBoard}
      onShowRepos={
        sidebar
          ? undefined
          : () => {
              reposFromOverview = true;
              openRepos();
            }
      }
      onAddAccount={() => {
        openSettings();
      }}
    />
  );
}

/** Repo list as a pushed page (compact, medium); the sidebar column elsewhere. */
export function ReposScreen() {
  const workspace = useWorkspace();
  const { back, trail, tab, repo, openRepo, openRepoSettings } = useRouter();
  const [returnFocus] = useState(workspace.repoReturnFocus);
  const { setRepoReturnFocus } = workspace;
  useEffect(() => {
    setRepoReturnFocus(null);
  }, [setRepoReturnFocus]);
  // Opened from the overview's button, which leaves with the overview, the focus would fall to the
  // page (#1158): the page's first control takes it, unless a row is to get it back.
  const backButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (returnFocus === null && focusLost(document.activeElement, document.body)) {
      backButton.current?.focus();
    }
  }, [returnFocus]);
  return (
    <div className="repos-page" data-testid="repos">
      <button
        ref={backButton}
        type="button"
        className="repos-page__back"
        onClick={back}
        data-testid="repos-back"
      >
        <Icon name="back" />
        {tabLabel(backTarget({ trail, tab }))}
      </button>
      <RepoSidebar
        workspace={workspace}
        selectedKey={repo}
        initialFocusId={returnFocus}
        onOpenRepo={(key) => {
          setRepoReturnFocus(`r:${key}`);
          openRepo(key);
        }}
        onOpenSettings={(account, name) => {
          setRepoReturnFocus(`r:${account}/${name}`);
          openRepoSettings(account, name);
        }}
        onOpenLine={setRepoReturnFocus}
      />
    </div>
  );
}

export function RepoScreen() {
  const workspace = useWorkspace();
  const router = useRouter();
  const { back, trail, tab, repo, repoFocus, takeRepoFocus, openDetail, showTab, navRequest } =
    router;
  const sidebar = useSidebarShown();
  // Reopened at the start (#881), the repository may be gone since: open its tab instead.
  const gone =
    workspace.loaded && trail.length === 0 && !workspace.repos.some((r) => r.key === repo);
  useEffect(() => {
    if (gone) showTab(tab);
  }, [gone, showTab, tab]);
  return (
    <RepoView
      workspace={workspace}
      repoKey={repo}
      backLabel={sidebar ? null : tabLabel(backTarget({ trail, tab }))}
      onBack={back}
      onOpenQuestion={openDetail}
      resetRequest={navRequest}
      focus={repoFocus}
      onFocusTaken={takeRepoFocus}
      onShown={router.showRepoShown}
      onOpenSettings={router.openRepoSettings}
      onOpenIssues={(account, fullName) => {
        router.showBoard("work", { filter: { repo: { account, fullName } } });
      }}
    />
  );
}
