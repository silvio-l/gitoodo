// Where the working copies live (#755), asked in the onboarding before anything is cloned: the
// clone folder with the free space of its drive and an estimate of what the clones need, and the
// folders that already hold the user's own checkouts. The user names those folders; the home
// scan only offers folders that really hold picked repos, and only what is ticked is used.
// Confirming stores both (`dispatch.clone_root`, `dispatch.projects_folders`); nothing is cloned
// here, the setup step queues the clones in the background.

import { useEffect, useId, useRef, useState, type RefObject } from "react";
import {
  copiesApply,
  copiesRepoSizes,
  copiesScan,
  copiesSpace,
  copiesSuggest,
  dispatcherSettings,
  getSettings,
  type CloneSpace,
  type CopyRepo,
  type FoundCopy,
} from "../../core/api";
import type { AccountConfig } from "../../core/types";
import { formatBytes, formatList, t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { FolderButton } from "../settings/FolderButton";
import { errorMessage } from "../quit/model";
import {
  DEFAULT_CLONE_ROOT,
  addFolder,
  estimate,
  homeNotice,
  plan,
  sizeKey,
  tight,
  type HomeScan,
  type Sizes,
} from "./copiesModel";
import { loadTargets } from "./setupRun";
import "../settings/FolderButton.css";
import "./Copies.css";

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly repos: readonly CopyRepo[]; readonly sizes: Sizes };

/** How long the clone folder field rests before its drive is looked up again. */
const SPACE_DELAY_MS = 300;

export function CopiesSetup({
  accounts,
  confirmRef,
  onReady,
  onBusy,
  onConfirmed,
}: {
  readonly accounts: readonly AccountConfig[];
  /** Filled with the confirm action once the step is loaded; the step's main button calls it. */
  readonly confirmRef: RefObject<(() => void) | null>;
  readonly onReady: (ready: boolean) => void;
  readonly onBusy: (busy: boolean) => void;
  /** Called once both folders are stored, with the forge sizes for the clone progress. */
  readonly onConfirmed: (sizes: Sizes) => void;
}) {
  const ids = useId();
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [round, setRound] = useState(0);
  const [cloneRoot, setCloneRoot] = useState<string | null>(null);
  const [folders, setFolders] = useState<readonly string[]>([]);
  const [found, setFound] = useState<readonly FoundCopy[]>([]);
  // The folder list the last finished search covered; a different list is still being searched.
  const [scanned, setScanned] = useState<string | null>(null);
  const [home, setHome] = useState<HomeScan>({ state: "loading" });
  const [space, setSpace] = useState<CloneSpace | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const accountIds = accounts.map((a) => a.id).join("\n");
  useEffect(() => {
    let live = true;
    const list = accountIds === "" ? [] : accountIds.split("\n");
    const read = (account: string) =>
      copiesRepoSizes(account).then(
        (sizes) => ({ account, sizes }),
        (error: unknown) => ({ account, error }),
      );
    Promise.all([getSettings(), dispatcherSettings(), Promise.all(list.map(read))]).then(
      ([settings, dispatch, results]) => {
        if (!live) return;
        const sizes = new Map<string, number | null>();
        const lists = results.map((r) => {
          if ("error" in r) return r;
          for (const [repo, kib] of Object.entries(r.sizes))
            sizes.set(sizeKey(r.account, repo), kib);
          return { account: r.account, repos: Object.keys(r.sizes) };
        });
        const loaded = loadTargets(lists, settings.disabled_repos);
        setCloneRoot((now) => now ?? (dispatch.form.clone_root || DEFAULT_CLONE_ROOT));
        setFolders(dispatch.form.projects_folders ?? []);
        setLoad(
          loaded.kind === "targets"
            ? { state: "ready", repos: loaded.targets, sizes }
            : { state: "failed" },
        );
      },
      () => {
        if (live) setLoad({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [accountIds, round]);

  const repos = load.state === "ready" ? load.repos : null;

  // The named folders are searched whenever the list changes.
  const folderKey = folders.join("\n");
  useEffect(() => {
    if (repos === null) return;
    let live = true;
    const named = folderKey === "" ? [] : folderKey.split("\n");
    copiesScan(named, repos).then(
      (scan) => {
        if (!live) return;
        setScanned(scan.folders.join("\n"));
        setFound(scan.found);
        // Stored as the core keeps them (`~/…`); the same list again ends the round trip.
        if (scan.folders.join("\n") !== folderKey) setFolders(scan.folders);
      },
      () => {
        if (live) setScanned(folderKey);
      },
    );
    return () => {
      live = false;
    };
  }, [repos, folderKey]);
  const scanning = repos !== null && scanned !== folderKey;

  // Suggestions from the bounded home scan, once per load. On macOS it leaves out the folders the
  // system asks about; the user can have them searched with the button below (#1114).
  useEffect(() => {
    if (repos === null) return;
    let live = true;
    copiesSuggest(repos).then(
      (result) => {
        if (live) setHome({ state: "ready", result, searchingGuarded: null });
      },
      () => {
        if (live) setHome({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [repos]);
  // The button goes away once clicked: the status line it starts takes the focus, so the keyboard
  // stays where the answer appears.
  const homeStatus = useRef<HTMLDivElement>(null);
  const searchingGuarded = home.state === "ready" && home.searchingGuarded !== null;
  useEffect(() => {
    if (searchingGuarded) homeStatus.current?.focus();
  }, [searchingGuarded]);
  const searchGuarded = (folders: readonly string[]) => {
    if (repos === null || home.state !== "ready") return;
    const before = home.result;
    setHome({ state: "ready", result: before, searchingGuarded: folders });
    copiesSuggest(repos, true).then(
      (result) => {
        setHome({ state: "ready", result, searchingGuarded: null });
      },
      () => {
        setHome({ state: "failed" });
      },
    );
  };

  useEffect(() => {
    if (cloneRoot === null || cloneRoot.trim() === "") return;
    let live = true;
    const timer = window.setTimeout(() => {
      copiesSpace(cloneRoot).then(
        (next) => {
          if (live) setSpace(next);
        },
        () => {
          if (live) setSpace(null);
        },
      );
    }, SPACE_DELAY_MS);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [cloneRoot]);

  const root = cloneRoot ?? "";
  const ready = load.state === "ready" && root.trim() !== "" && !busy;
  const confirm = () => {
    if (load.state !== "ready" || root.trim() === "") return;
    setBusy(true);
    onBusy(true);
    setFailed(null);
    copiesApply(root, folders).then(
      () => {
        setBusy(false);
        onBusy(false);
        onConfirmed(load.sizes);
      },
      (err: unknown) => {
        setBusy(false);
        onBusy(false);
        setFailed(errorMessage(err));
      },
    );
  };
  useEffect(() => {
    confirmRef.current = ready ? confirm : null;
  });
  useEffect(() => {
    onReady(ready);
  }, [ready, onReady]);

  if (load.state === "loading") {
    return (
      <p className="settings-page__hint" role="status" data-testid="onboarding-copies-loading">
        {t("onboarding.setupLoading")}
      </p>
    );
  }
  if (load.state === "failed") {
    return (
      <ErrorBar
        message={t("copies.loadFailed")}
        actionLabel={t("copies.retry")}
        onAction={() => {
          setLoad({ state: "loading" });
          setRound((r) => r + 1);
        }}
        testId="onboarding-copies-load-error"
      />
    );
  }

  const split = plan(load.repos, found);
  const need = estimate(split.toClone, load.sizes);
  const free = space?.free_bytes ?? null;
  const spaceText = [
    free === null ? t("copies.freeUnknown") : t("copies.free", { free: formatBytes(free) }),
    split.toClone.length === 0
      ? t("copies.nothingToClone")
      : need.bytes > 0
        ? tp("copies.estimate", split.toClone.length, {
            size: formatBytes(need.bytes),
          })
        : null,
    need.unknown > 0 && need.bytes > 0 ? tp("copies.estimateUnknown", need.unknown) : null,
  ]
    .filter((s) => s !== null)
    .join(" · ");
  const offered = home.state === "ready" ? home.result.suggestions : [];
  const notice = homeNotice(home);
  const searching = home.state === "ready" ? home.searchingGuarded : null;

  return (
    <div className="onboarding__setup copies" data-testid="onboarding-copies">
      <div className="wizard-field" data-testid="onboarding-copies-root">
        <label className="wizard-label" htmlFor={`${ids}-root`}>
          {t("copies.cloneRoot")}
        </label>
        <div className="folder-field">
          <Input
            id={`${ids}-root`}
            type="text"
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            value={root}
            disabled={busy}
            aria-describedby={`${ids}-space`}
            onChange={(e) => {
              setCloneRoot(e.target.value);
            }}
            data-testid="onboarding-copies-root-input"
          />
          <FolderButton
            testId="onboarding-copies-root-choose"
            start={root}
            disabled={busy}
            onPick={setCloneRoot}
          />
        </div>
        <span className="wizard-hint" id={`${ids}-space`} data-testid="onboarding-copies-space">
          {spaceText}
        </span>
        {tight(need.bytes, free) && (
          <p className="copies__warn" role="status" data-testid="onboarding-copies-tight">
            {t("copies.tight")}
          </p>
        )}
      </div>

      <section
        className="copies__section"
        aria-labelledby={`${ids}-checkouts`}
        data-testid="onboarding-copies-checkouts"
      >
        <p className="wizard-label" id={`${ids}-checkouts`}>
          {t("copies.checkoutsTitle")}
        </p>
        <p className="settings-switch__hint">{t("copies.checkoutsText")}</p>
        {folders.length > 0 && (
          <ul className="onboarding__setup-list" data-testid="onboarding-copies-folders">
            {folders.map((folder) => (
              <li key={folder} className="onboarding__setup-row copies__folder">
                <Icon name="folder" />
                <span className="onboarding__setup-name" title={folder}>
                  {folder}
                </span>
                <button
                  type="button"
                  className="icon-button"
                  disabled={busy}
                  aria-label={t("copies.remove", { folder })}
                  title={t("copies.remove", { folder })}
                  onClick={() => {
                    setFolders(folders.filter((f) => f !== folder));
                  }}
                  data-testid="onboarding-copies-folder-remove"
                >
                  <Icon name="close" />
                </button>
              </li>
            ))}
          </ul>
        )}
        <div>
          <FolderButton
            testId="onboarding-copies-add"
            start=""
            add
            disabled={busy}
            onPick={(path) => {
              setFolders(addFolder(folders, path));
            }}
          />
        </div>
        {offered.length > 0 && (
          <fieldset className="copies__suggestions" data-testid="onboarding-copies-suggestions">
            <legend className="settings-switch__hint">{t("copies.suggestionHint")}</legend>
            {offered.map((s) => (
              <label key={s.folder} className="onboarding__repo">
                <input
                  type="checkbox"
                  checked={folders.includes(s.folder)}
                  disabled={busy}
                  onChange={(e) => {
                    setFolders(
                      e.target.checked
                        ? addFolder(folders, s.folder)
                        : folders.filter((f) => f !== s.folder),
                    );
                  }}
                  data-testid="onboarding-copies-suggestion"
                />
                <span>{tp("copies.suggestion", s.repos, { folder: s.folder })}</span>
              </label>
            ))}
          </fieldset>
        )}
        <div
          ref={homeStatus}
          role="status"
          tabIndex={-1}
          className="copies__home"
          data-testid="onboarding-copies-home"
        >
          {notice.status === "searching" && (
            <p className="settings-switch__hint" data-testid="onboarding-copies-suggesting">
              {t("copies.suggesting")}
            </p>
          )}
          {notice.status === "searchingGuarded" && searching !== null && (
            <p className="settings-switch__hint" data-testid="onboarding-copies-suggesting">
              {t("copies.guardedSearching", { folders: formatList(searching) })}
            </p>
          )}
          {notice.status === "none" && (
            <p className="settings-switch__hint" data-testid="onboarding-copies-suggest-none">
              {t("copies.suggestNone")}
            </p>
          )}
          {notice.status === "failed" && (
            <p className="settings-switch__hint" data-testid="onboarding-copies-suggest-failed">
              {t("copies.suggestFailed")}
            </p>
          )}
          {notice.denied.length > 0 && (
            <p className="copies__warn" data-testid="onboarding-copies-denied">
              {t("copies.guardedDenied", { folders: formatList(notice.denied) })}
            </p>
          )}
        </div>
        {notice.offer.length > 0 && (
          <div className="copies__guarded" data-testid="onboarding-copies-guarded">
            {notice.denied.length === 0 && (
              <p className="settings-switch__hint" id={`${ids}-guarded`}>
                {t("copies.guardedText", { folders: formatList(notice.offer) })}
              </p>
            )}
            <div>
              <Button
                variant="secondary"
                busy={busy}
                aria-describedby={notice.denied.length === 0 ? `${ids}-guarded` : undefined}
                onClick={() => {
                  searchGuarded(notice.offer);
                }}
                data-testid="onboarding-copies-guarded-search"
              >
                {notice.denied.length === 0 ? t("copies.guardedSearch") : t("copies.guardedRetry")}
              </Button>
            </div>
          </div>
        )}
      </section>

      {load.repos.length === 0 ? (
        <p className="settings-page__hint" data-testid="onboarding-copies-none">
          {t("copies.noRepos")}
        </p>
      ) : (
        <div className="copies__plan" aria-busy={scanning} data-testid="onboarding-copies-plan">
          {scanning && (
            <p
              className="settings-switch__hint"
              role="status"
              data-testid="onboarding-copies-scanning"
            >
              {t("copies.scanning")}
            </p>
          )}
          {split.found.length > 0 && (
            <div>
              <p className="wizard-label">{tp("copies.found", split.found.length)}</p>
              <ul
                className="onboarding__setup-list onboarding__setup-repos"
                data-testid="onboarding-copies-found"
              >
                {split.found.map((f) => (
                  <li
                    key={`${f.account}/${f.repo}`}
                    className="onboarding__setup-row onboarding__setup-row--done"
                  >
                    <span className="onboarding__setup-mark" aria-hidden="true">
                      <Icon name="check" />
                    </span>
                    <span className="onboarding__setup-name" title={f.repo}>
                      {f.repo}
                    </span>
                    <span className="settings-switch__hint copies__path" title={f.path}>
                      {f.path}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {split.toClone.length > 0 && (
            <div>
              <p className="wizard-label">{tp("copies.toClone", split.toClone.length)}</p>
              <ul
                className="onboarding__setup-list onboarding__setup-repos"
                data-testid="onboarding-copies-clone"
              >
                {split.toClone.map((r) => {
                  const kib = load.sizes.get(sizeKey(r.account, r.repo));
                  return (
                    <li key={`${r.account}/${r.repo}`} className="onboarding__setup-row">
                      <span className="onboarding__setup-mark" aria-hidden="true" />
                      <span className="onboarding__setup-name" title={r.repo}>
                        {r.repo}
                      </span>
                      {kib != null && (
                        <span className="settings-switch__hint">{formatBytes(kib * 1024)}</span>
                      )}
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
        </div>
      )}
      {failed !== null && (
        <ErrorBar
          message={t("copies.applyFailed", { message: failed })}
          testId="onboarding-copies-error"
        />
      )}
    </div>
  );
}
