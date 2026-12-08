// "Release entfernen …" (#1476): a release the person does not want goes in one confirmed step.
// The sheet reads what removing would do (only reads), then shows the choices that matter: where
// the open issues go (the next release by default), delete or only close the milestone (what the
// finished issues keep), and a tag Gitoodo made for a release never published. A release that
// cannot go (a GitLab group milestone, a release run in progress) says why and offers nothing.
// Deleting cannot be undone on the forge; the sheet says so once, calmly, next to the button.
// Confirming closes the sheet at once (#1512): the release's row shows the removal step by step.

import { useEffect, useId, useState } from "react";
import {
  previewReleaseRemoval,
  type ReleaseDestination,
  type ReleaseRemoval,
  type ReleaseRemovePreview,
  type ReleaseRemoveRefusal,
  type ReleaseRemoveRequest,
} from "../../core/api";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Sheet, type ReleaseTarget } from "./ReleaseDialogs";
import type { ReleaseRef } from "./ReleaseRunDialogs";

type Read =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly preview: ReleaseRemovePreview };

/** Where the open issues go, as a radio key: `next`, `none` or `release:<id>`. */
type DestKey = string;

function destinationOf(key: DestKey): ReleaseDestination {
  if (key === "next") return { kind: "next" };
  if (key === "none") return { kind: "none" };
  return { kind: "release", id: Number(key.slice("release:".length)) };
}

/** The text of a refusal that rules out every way. */
export function refusalText(refusal: ReleaseRemoveRefusal, title: string): string {
  switch (refusal.reason) {
    case "group_milestone":
      return t("releaseRemove.group", { title });
    case "run_active":
      return t("releaseRemove.runActive", { version: refusal.version });
    case "not_found":
    case "published":
      return t("releaseRemove.notFound");
  }
}

/** The note the release view shows after the removal: "v1.0.0 entfernt · 4 Issues nach v0.1.0". */
export function removalNote(
  done: Extract<ReleaseRemoval, { outcome: "done" }>,
  toNext = false,
): string {
  const head = t(done.mode === "delete" ? "releaseRemove.deleted" : "releaseRemove.closed", {
    title: done.title,
  });
  const count = done.moved.length;
  const to = done.moved_to ?? null;
  const parts = [
    count === 0
      ? `${head}.`
      : `${head} · ${
          to === null
            ? tp(toNext ? "releaseRemove.movedNext" : "releaseRemove.movedOut", count)
            : tp("releaseRemove.movedTo", count, { title: to })
        }.`,
  ];
  if (done.tag_failed !== null) parts.push(t("releaseRemove.tagFailed", { tag: done.tag_failed }));
  return parts.join(" ");
}

export function ReleaseRemoveDialog({
  target,
  release,
  closing = false,
  onConfirm,
  onClose,
}: {
  readonly target: ReleaseTarget;
  readonly release: ReleaseRef;
  /** "Schließen …" from the release's menu (#1499): starts at closing. */
  readonly closing?: boolean;
  /** The person confirmed; the view runs it and closes the sheet. */
  readonly onConfirm: (request: ReleaseRemoveRequest, preview: ReleaseRemovePreview) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const [read, setRead] = useState<Read>({ state: "loading" });
  const [dest, setDest] = useState<DestKey>("next");
  const [mode, setMode] = useState<"delete" | "close" | null>(closing ? "close" : null);
  const [unlink, setUnlink] = useState(false);
  const [dropTag, setDropTag] = useState(false);

  useEffect(() => {
    let live = true;
    previewReleaseRemoval(target.accountId, target.fullName, release.id).then(
      (preview) => {
        if (live) setRead({ state: "ready", preview });
      },
      () => {
        if (live) setRead({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [target.accountId, target.fullName, release.id]);

  const preview = read.state === "ready" ? read.preview : null;
  const refusal = preview?.refusal ?? null;
  const published = preview?.delete_refusal ?? null;
  // Deleting is what "entfernen" means; a published release can only be closed.
  const chosen = mode ?? (published === null ? "delete" : "close");
  const title =
    preview?.title !== undefined && preview.title !== "" ? preview.title : release.title;
  const open = preview?.open.length ?? 0;
  const closed = preview?.closed ?? 0;
  // "The next release" covers the first other release when it becomes the next one.
  const others = (preview?.others ?? []).filter((o) => o.title !== preview?.next_after);

  const save = () => {
    if (preview === null || refusal !== null) return;
    onConfirm(
      {
        milestone: preview.id,
        mode: chosen,
        open_to: destinationOf(dest),
        unlink_closed: chosen === "close" && unlink,
        delete_tag: preview.tag !== null && dropTag,
      },
      preview,
    );
  };

  const radio = (key: DestKey, label: string) => (
    <label key={key} className="release-choice__option">
      <input
        type="radio"
        name={`${ids}-dest`}
        checked={dest === key}
        onChange={() => {
          setDest(key);
        }}
        data-testid={`release-remove-to-${key.replace(":", "-")}`}
      />
      <span className="release-choice__name">
        <bdi>{label}</bdi>
      </span>
    </label>
  );

  return (
    <Sheet testId="release-remove-dialog" busy={false} titleId={`${ids}-title`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          <bdi>{t(closing ? "releaseMenu.closeTitle" : "releaseRemove.title", { title })}</bdi>
        </h2>
        <p className="release-dialog__repo">{target.fullName}</p>
        {read.state === "loading" && (
          <p className="label-dialog__text" role="status">
            {t("releaseRemove.loading")}
          </p>
        )}
        {read.state === "failed" && (
          <ErrorBar message={t("releaseRemove.loadFailed")} testId="release-remove-load-error" />
        )}
        {refusal !== null && (
          <p className="label-dialog__text" data-testid="release-remove-refusal">
            {refusalText(refusal, title)}
          </p>
        )}
        {preview !== null && refusal === null && (
          <>
            {open > 0 && (
              <fieldset className="release-choice">
                <legend className="label-dialog__field" data-testid="release-remove-open">
                  {tp("releaseRemove.open", open)}
                </legend>
                {radio(
                  "next",
                  preview.next_after === null
                    ? t("releaseRemove.toNextUnnamed")
                    : t("releaseRemove.toNext", { title: preview.next_after }),
                )}
                {others.map((o) =>
                  radio(
                    `release:${String(o.id)}`,
                    t("releaseRemove.toRelease", { title: o.title }),
                  ),
                )}
                {radio("none", t("releaseRemove.toNone"))}
              </fieldset>
            )}
            <fieldset className="release-choice">
              <legend className="label-dialog__field">{t("releaseRemove.how")}</legend>
              <label className="release-choice__option">
                <input
                  type="radio"
                  name={`${ids}-mode`}
                  checked={chosen === "delete"}
                  disabled={published !== null}
                  onChange={() => {
                    setMode("delete");
                  }}
                  data-testid="release-remove-delete"
                />
                <span className="release-choice__name">{t("releaseRemove.delete")}</span>
                <span className="release-choice__hint">
                  {published !== null && published.reason === "published"
                    ? t("releaseRemove.published", { tag: published.tag })
                    : closed > 0
                      ? tp("releaseRemove.deleteClosed", closed)
                      : t("releaseRemove.deleteHint")}
                </span>
              </label>
              <label className="release-choice__option">
                <input
                  type="radio"
                  name={`${ids}-mode`}
                  checked={chosen === "close"}
                  onChange={() => {
                    setMode("close");
                  }}
                  data-testid="release-remove-close"
                />
                <span className="release-choice__name">{t("releaseRemove.close")}</span>
                <span className="release-choice__hint">{t("releaseRemove.closeHint")}</span>
              </label>
            </fieldset>
            {chosen === "close" && closed > 0 && (
              <label className="label-dialog__label label-dialog__check">
                <input
                  type="checkbox"
                  checked={unlink}
                  onChange={(event) => {
                    setUnlink(event.target.checked);
                  }}
                  data-testid="release-remove-unlink"
                />
                <span>{tp("releaseRemove.unlink", closed)}</span>
              </label>
            )}
            {preview.tag !== null && (
              <label className="label-dialog__label label-dialog__check">
                <input
                  type="checkbox"
                  checked={dropTag}
                  aria-describedby={`${ids}-tag-hint`}
                  onChange={(event) => {
                    setDropTag(event.target.checked);
                  }}
                  data-testid="release-remove-tag"
                />
                <span>
                  <bdi>{t("releaseRemove.tag", { tag: preview.tag })}</bdi>
                </span>
              </label>
            )}
            {preview.tag !== null && (
              <p className="label-dialog__hint" id={`${ids}-tag-hint`}>
                {t("releaseRemove.tagHint")}
              </p>
            )}
            {chosen === "delete" && (
              <p className="label-dialog__hint" data-testid="release-remove-irreversible">
                {t("releaseRemove.irreversible")}
              </p>
            )}
          </>
        )}
        <div className="label-dialog__actions">
          {refusal !== null || read.state === "failed" ? (
            <Button variant="primary" onClick={onClose} data-testid="release-remove-dismiss">
              {t("releaseRemove.dismiss")}
            </Button>
          ) : (
            <>
              <Button variant="secondary" onClick={onClose} data-testid="release-remove-cancel">
                {t("releasePlan.cancel")}
              </Button>
              <Button
                variant="primary"
                type="submit"
                disabled={preview === null}
                data-testid="release-remove-submit"
              >
                {t(
                  chosen === "delete"
                    ? "releaseRemove.confirmDelete"
                    : "releaseRemove.confirmClose",
                  { title },
                )}
              </Button>
            </>
          )}
        </div>
      </form>
    </Sheet>
  );
}
