import { useEffect, useState } from "react";
import { buildVariant } from "../../core/api";
import { supportChannel, type SupportChannel } from "./logic";

/** The distribution channel, `null` while the build is still being asked; unknown on failure. */
export function useSupportChannel(): SupportChannel | null {
  const [channel, setChannel] = useState<SupportChannel | null>(null);
  useEffect(() => {
    buildVariant().then(
      (build) => {
        setChannel(supportChannel(build));
      },
      () => {
        setChannel(supportChannel(null));
      },
    );
  }, []);
  return channel;
}
