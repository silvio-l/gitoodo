// Startup selection (#490): the Tauri adapter inside the desktop runtime, otherwise the browser
// adapter with demo data. The condition is statically false in production desktop builds, so the
// demo chunk is dropped there; `vite build --mode browser` keeps it.

import { setPlatform } from "./platform";
import { insideTauri } from "./tauri";

export async function installPlatform(): Promise<void> {
  if (insideTauri()) return;
  if (import.meta.env.DEV || import.meta.env.MODE === "browser") {
    const { browserPlatform } = await import("./browser");
    setPlatform(browserPlatform);
  }
}
