/** The two backend calls that release and restore the global shortcut. */
export interface ShortcutRegistry {
  readonly suspend: () => Promise<void>;
  readonly resume: () => Promise<void>;
}

/**
 * Keeps suspend and resume balanced while the recorder listens: `hold` releases the global
 * shortcut once, `release` restores it once, however often either is called (start, stop,
 * Esc, blur, unmount). `onResumeFailed` gets the error when the combination was taken meanwhile.
 */
export function shortcutSuspension(
  registry: ShortcutRegistry,
  onResumeFailed: (err: unknown) => void,
) {
  let held = false;
  return {
    hold() {
      if (held) return;
      held = true;
      // Without the release the hotkey may still fire while recording; nothing else breaks.
      registry.suspend().catch(() => undefined);
    },
    release() {
      if (!held) return;
      held = false;
      registry.resume().catch(onResumeFailed);
    },
  };
}
