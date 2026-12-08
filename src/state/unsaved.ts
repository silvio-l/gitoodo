// Nothing typed is lost when the app quits or restarts (#1346). Settings save by themselves
// (#935): a typed value after a short pause, every save through a queue per panel. Quitting or
// restarting in that pause, or while a save still runs, would drop it. Fields with typed text and
// panels with save queues register here; before the app goes, `saveBeforeQuit` saves every typed
// value now and waits for the saves, at most `QUIT_SAVE_WAIT_MS`.

/** The longest the app waits for its saves before it quits anyway. */
const QUIT_SAVE_WAIT_MS = 2_500;

const typed = new Set<() => void>();
const saving = new Set<() => Promise<unknown>>();

/** A field whose typed text `flush` saves now; the returned function takes it off again. */
export function holdTyped(flush: () => void): () => void {
  typed.add(flush);
  return () => {
    typed.delete(flush);
  };
}

/** A panel whose saves `settled` waits for; the returned function takes it off again. */
export function holdSaves(settled: () => Promise<unknown>): () => void {
  saving.add(settled);
  return () => {
    saving.delete(settled);
  };
}

/**
 * Saves every typed value now, then waits until the saves are done (or `limit` ms passed). A
 * failing field or save never keeps the app from quitting.
 */
export async function saveBeforeQuit(limit = QUIT_SAVE_WAIT_MS): Promise<void> {
  // First the typed values, so their saves are queued before anything waits for the queues.
  for (const flush of [...typed]) {
    try {
      flush();
    } catch {
      // The app quits all the same.
    }
  }
  const waits = [...saving].map((settled) =>
    Promise.resolve()
      .then(settled)
      .catch(() => undefined),
  );
  if (waits.length === 0) return;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<void>((resolve) => {
    timer = setTimeout(resolve, limit);
  });
  await Promise.race([Promise.all(waits), timeout]);
  clearTimeout(timer);
}
