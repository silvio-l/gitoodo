import { useEffect, useState } from "react";
import { buildVariant, type BuildInfo } from "../core/api";

let cachedBuild: BuildInfo | null = null;
let knownBuild: Promise<BuildInfo> | undefined;

export function useBuildInfo(): BuildInfo | null {
  const [build, setBuild] = useState<BuildInfo | null>(cachedBuild);
  useEffect(() => {
    if (cachedBuild !== null) return;
    let active = true;
    knownBuild ??= buildVariant().then(
      (value) => {
        cachedBuild = value;
        return value;
      },
      (error: unknown) => {
        knownBuild = undefined;
        throw error;
      },
    );
    knownBuild.then(
      (value) => {
        if (active) setBuild(value);
      },
      () => undefined,
    );
    return () => {
      active = false;
    };
  }, []);
  return build;
}
