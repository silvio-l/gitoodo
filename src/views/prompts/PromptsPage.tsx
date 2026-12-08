// Settings → Prompt library (#1820): every saved prompt with search and tag filter, to add, change,
// copy and delete; import from files (other tools' collections, the coding agents' command files,
// plain text) and export for other computers and tools. It also says where the prompts are used,
// so the "Prompts" buttons there are found.

import { useMemo, useRef, useState } from "react";
import { copyText } from "../../core/share";
import {
  promptDelete,
  promptExportSave,
  promptImportPick,
  type ExportFormat,
  type ImportPreview,
  type Prompt,
} from "../../core/promptsApi";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { SectionHeader } from "../../ui/SectionHeader";
import { searchInputProps } from "../../ui/searchInput";
import { Page } from "../settings/GeneralPages";
import { addExamples } from "./examples";
import { PromptEditor } from "./PromptEditor";
import { allTags, excerpt, searchPrompts, titleOrder } from "./promptModel";
import { loadPrompts, setPrompts, usePromptLibrary } from "./promptStore";
import { ExportDialog, ImportDialog } from "./PromptTransfer";
import "./Prompts.css";

const PAGE = "settings-prompts";

type Editing = { readonly id: string | null; readonly prompt: Prompt | null } | null;

function PromptRow({
  prompt,
  busy,
  confirming,
  onEdit,
  onCopy,
  onAskDelete,
  onCancelDelete,
  onDelete,
}: {
  readonly prompt: Prompt;
  readonly busy: boolean;
  readonly confirming: boolean;
  readonly onEdit: () => void;
  readonly onCopy: () => void;
  readonly onAskDelete: () => void;
  readonly onCancelDelete: () => void;
  readonly onDelete: () => void;
}) {
  const testId = `${PAGE}-row-${prompt.id}`;
  return (
    <li className="prompt-row" data-testid={testId}>
      <h4 className="prompt-row__title">
        {prompt.title}
        {prompt.tags.map((tag) => (
          <span key={tag} className="prompt-tag">
            #{tag}
          </span>
        ))}
      </h4>
      <p className="prompt-row__excerpt">{excerpt(prompt.text, 220)}</p>
      {confirming ? (
        <div className="prompt-row__actions" role="group" aria-label={prompt.title}>
          <p className="prompt-row__confirm">{t("prompts.deleteAsk", { title: prompt.title })}</p>
          <Button
            variant="secondary"
            busy={busy}
            onClick={onCancelDelete}
            autoFocus
            data-testid={`${testId}-keep`}
          >
            {t("prompts.deleteKeep")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            onClick={onDelete}
            data-testid={`${testId}-confirm`}
          >
            {t("prompts.delete")}
          </Button>
        </div>
      ) : (
        <div className="prompt-row__actions">
          <Button
            variant="secondary"
            busy={busy}
            aria-label={t("prompts.editLabel", { title: prompt.title })}
            onClick={onEdit}
            data-testid={`${testId}-edit`}
          >
            {t("prompts.edit")}
          </Button>
          <Button
            variant="secondary"
            aria-label={t("prompts.copyLabel", { title: prompt.title })}
            onClick={onCopy}
            data-testid={`${testId}-copy`}
          >
            <Icon name="copy" />
            {t("prompts.copy")}
          </Button>
          <Button
            variant="secondary"
            busy={busy}
            aria-label={t("prompts.deleteLabel", { title: prompt.title })}
            onClick={onAskDelete}
            data-testid={`${testId}-delete`}
          >
            {t("prompts.delete")}
          </Button>
        </div>
      )}
    </li>
  );
}

export function PromptsPage({ onBack }: { readonly onBack: () => void }) {
  const library = usePromptLibrary();
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<Editing>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [exporting, setExporting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  const statusLine = useRef<HTMLParagraphElement>(null);

  const all = useMemo(
    () => (library.state === "ready" ? titleOrder(library.prompts) : []),
    [library],
  );
  const shown = useMemo(() => searchPrompts(all, query), [all, query]);
  const tags = useMemo(() => allTags(all), [all]);
  const searching = query.trim() !== "";

  const say = (text: string) => {
    setStatus(text);
    setError(null);
  };

  const run = (work: Promise<void>, failure: string) => {
    setBusy(true);
    work
      .catch(() => {
        setError(failure);
      })
      .finally(() => {
        setBusy(false);
      });
  };

  const importFiles = () => {
    setError(null);
    run(
      promptImportPick(t("prompts.importDialog"), t("prompts.importFilter")).then((found) => {
        if (found !== null) setPreview(found);
      }),
      t("prompts.importFailed"),
    );
  };

  const exportFile = async (format: ExportFormat, onlyShown: boolean) => {
    const ids = onlyShown ? shown.map((p) => p.id) : null;
    const written = await promptExportSave(
      {
        title: t("prompts.exportDialog"),
        filter: t("prompts.exportFilter"),
        fileName: t("prompts.exportFileName"),
      },
      format,
      ids,
    );
    setExporting(false);
    if (written !== null) say(tp("prompts.exported", written));
  };

  const toggleTag = (tag: string) => {
    const word = `#${tag}`;
    const words = query.split(/\s+/).filter(Boolean);
    const has = words.some((w) => w.toLocaleLowerCase() === word.toLocaleLowerCase());
    setQuery(
      has
        ? words.filter((w) => w.toLocaleLowerCase() !== word.toLocaleLowerCase()).join(" ")
        : [...words, word].join(" "),
    );
  };
  const tagActive = (tag: string) =>
    query.split(/\s+/).some((w) => w.toLocaleLowerCase() === `#${tag}`.toLocaleLowerCase());

  return (
    <Page
      page="prompts"
      title={t("prompts.pageTitle")}
      hint={t("prompts.pageHint")}
      onBack={onBack}
    >
      <div className="prompts-toolbar">
        <Button
          variant="primary"
          busy={busy}
          disabled={library.state !== "ready"}
          onClick={() => {
            setEditing({ id: null, prompt: null });
          }}
          data-testid={`${PAGE}-new`}
        >
          <Icon name="plus" />
          {t("prompts.newPrompt")}
        </Button>
        <Button
          variant="secondary"
          busy={busy}
          disabled={library.state !== "ready"}
          onClick={importFiles}
          data-testid={`${PAGE}-import`}
        >
          {t("prompts.import")}
        </Button>
        <Button
          variant="secondary"
          busy={busy}
          disabled={all.length === 0}
          onClick={() => {
            setExporting(true);
          }}
          data-testid={`${PAGE}-export`}
        >
          {t("prompts.export")}
        </Button>
      </div>
      {library.state === "loading" && (
        <EmptyState role="status" data-testid={`${PAGE}-loading`}>
          {t("prompts.loading")}
        </EmptyState>
      )}
      {library.state === "failed" && (
        <ErrorBar
          message={t("prompts.loadFailed")}
          actionLabel={t("prompts.retry")}
          onAction={() => {
            void loadPrompts(true);
          }}
          log
          testId={`${PAGE}-load-error`}
        />
      )}
      {library.state === "ready" && (
        <section
          className="settings-section"
          aria-labelledby={`${PAGE}-list-title`}
          data-testid={`${PAGE}-list`}
        >
          <SectionHeader
            title={t("prompts.listTitle")}
            id={`${PAGE}-list-title`}
            hidden={all.length === 0}
          />
          {all.length === 0 ? (
            <div className="prompts-empty">
              <EmptyState className="prompts-empty__text" data-testid={`${PAGE}-empty`}>
                {t("prompts.pageEmpty")}
              </EmptyState>
              <div className="prompts-toolbar prompts-empty-actions">
                <Button
                  variant="secondary"
                  busy={busy}
                  onClick={() => {
                    run(
                      addExamples().then((added) => {
                        say(tp("prompts.examplesAdded", added.added));
                      }),
                      t("prompts.saveFailed"),
                    );
                  }}
                  data-testid={`${PAGE}-examples`}
                >
                  {t("prompts.addExamples")}
                </Button>
              </div>
            </div>
          ) : (
            <>
              <input
                type="search"
                {...searchInputProps}
                className="input prompts-search"
                value={query}
                placeholder={t("prompts.searchPlaceholder")}
                aria-label={t("prompts.search")}
                onChange={(event) => {
                  setQuery(event.target.value);
                }}
                onKeyDown={(event) => {
                  if (event.key !== "Escape" || query === "") return;
                  event.preventDefault();
                  event.stopPropagation();
                  setQuery("");
                }}
                data-testid={`${PAGE}-search`}
              />
              {tags.length > 0 && (
                <ul className="prompts-tags" aria-label={t("prompts.tagFilter")}>
                  {tags.map((tag) => (
                    <li key={tag}>
                      <button
                        type="button"
                        aria-pressed={tagActive(tag)}
                        onClick={() => {
                          toggleTag(tag);
                        }}
                        data-testid={`${PAGE}-tag-${tag}`}
                      >
                        #{tag}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              <p className="visually-hidden" role="status">
                {searching ? tp("prompts.count", shown.length) : ""}
              </p>
              {shown.length === 0 ? (
                <EmptyState data-testid={`${PAGE}-no-match`}>
                  {t("prompts.noMatch", { query: query.trim() })}
                </EmptyState>
              ) : (
                <Card as="ul">
                  {shown.map((prompt) => (
                    <PromptRow
                      key={prompt.id}
                      prompt={prompt}
                      busy={busy}
                      confirming={confirming === prompt.id}
                      onEdit={() => {
                        setConfirming(null);
                        setEditing({ id: prompt.id, prompt });
                      }}
                      onCopy={() => {
                        void copyText(prompt.text).then((ok) => {
                          say(t(ok ? "prompts.copied" : "prompts.copyFailed"));
                        });
                      }}
                      onAskDelete={() => {
                        setConfirming(prompt.id);
                      }}
                      onCancelDelete={() => {
                        setConfirming(null);
                      }}
                      onDelete={() => {
                        run(
                          promptDelete(prompt.id).then((list) => {
                            setPrompts(list);
                            setConfirming(null);
                            say(t("prompts.deleted", { title: prompt.title }));
                            statusLine.current?.focus();
                          }),
                          t("prompts.saveFailed"),
                        );
                      }}
                    />
                  ))}
                </Card>
              )}
            </>
          )}
        </section>
      )}
      <section
        className="settings-section"
        aria-labelledby={`${PAGE}-where-title`}
        data-testid={`${PAGE}-where`}
      >
        <SectionHeader title={t("prompts.whereTitle")} id={`${PAGE}-where-title`} />
        <Card>
          <ul className="prompts-where">
            <li>{t("prompts.whereSession")}</li>
            <li>{t("prompts.whereChat")}</li>
            <li>{t("prompts.whereTask")}</li>
          </ul>
          <p className="prompts-formats">{t("prompts.formats")}</p>
        </Card>
      </section>
      {error !== null && <ErrorBar message={error} log testId={`${PAGE}-error`} />}
      <p
        ref={statusLine}
        className="settings-status"
        aria-live="polite"
        tabIndex={-1}
        data-testid={`${PAGE}-status`}
      >
        {status}
      </p>
      {editing !== null && (
        <PromptEditor
          id={editing.id}
          initial={
            editing.prompt === null
              ? { title: "", text: "", tags: [] }
              : {
                  title: editing.prompt.title,
                  text: editing.prompt.text,
                  tags: editing.prompt.tags,
                }
          }
          onSaved={() => {
            setEditing(null);
            say(t("prompts.saved"));
          }}
          onClose={() => {
            setEditing(null);
          }}
        />
      )}
      {preview !== null && (
        <ImportDialog
          preview={preview}
          onDone={(added) => {
            setPreview(null);
            say(
              added.duplicates > 0
                ? `${tp("prompts.imported", added.added)} ${tp("prompts.importKnown", added.duplicates)}`
                : tp("prompts.imported", added.added),
            );
          }}
          onClose={() => {
            setPreview(null);
          }}
        />
      )}
      {exporting && (
        <ExportDialog
          total={all.length}
          shown={searching ? shown.length : null}
          onExport={exportFile}
          onClose={() => {
            setExporting(false);
          }}
        />
      )}
    </Page>
  );
}
