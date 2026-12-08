// Shows the inquiry dialog (#2368) wherever it was opened from (`inquiryOpener`).

import { plannedReleases } from "../dashboard/releaseEdit";
import { useWorkspace } from "../sidebar/workspace";
import { InquiryDialog } from "./InquiryDialog";
import { closeInquiry, useInquiryOpen } from "./inquiryOpener";

export function InquiryHost() {
  const open = useInquiryOpen();
  const workspace = useWorkspace();
  if (open === null) return null;
  return (
    <InquiryDialog
      repos={workspace.repos}
      repo={open.repo}
      releasesOf={(account, repo) => plannedReleases(workspace.readModel, account, repo)}
      onClose={closeInquiry}
    />
  );
}
