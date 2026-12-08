// Long settings pages take the whole content width next to the sidebar (#1343): the token
// wizard, the setup assistant and the project flow ask the settings frame to fold the section
// list away while they are open. Outside the settings (onboarding, worker accounts) nothing
// listens and the claim does nothing.

import { createContext, use, useLayoutEffect } from "react";

/** Claims the full width; the returned function gives it back. */
type Claim = () => () => void;

export const FullWidthClaim = createContext<Claim | null>(null);

/** Folds the settings section list away while the calling page is shown. */
export function useFullWidthPage(): void {
  const claim = use(FullWidthClaim);
  // Before the first paint, so the page never shows squeezed for one frame.
  useLayoutEffect(() => claim?.(), [claim]);
}
