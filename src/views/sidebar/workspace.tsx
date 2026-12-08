// One repo workspace for the whole shell (#492): the sidebar, the repo list page, the overview and
// the repo page read the same instance, so filters and groups never drift apart.

import { createContext, use, type ReactNode } from "react";
import { useStartTimings, useStartViewSaver } from "../../state/useStartView";
import { useRepoWorkspace, type RepoWorkspace } from "./useRepoWorkspace";

const RepoWorkspaceContext = createContext<RepoWorkspace | null>(null);

export function RepoWorkspaceProvider({ children }: { readonly children: ReactNode }) {
  const workspace = useRepoWorkspace();
  // The next start paints this view at once; this start's stages go to the log (#940).
  useStartViewSaver(workspace.readModel);
  useStartTimings(workspace.freshness, workspace.progress);
  return <RepoWorkspaceContext value={workspace}>{children}</RepoWorkspaceContext>;
}

export function useWorkspace(): RepoWorkspace {
  const workspace = use(RepoWorkspaceContext);
  if (workspace === null) throw new Error("useWorkspace outside RepoWorkspaceProvider");
  return workspace;
}
