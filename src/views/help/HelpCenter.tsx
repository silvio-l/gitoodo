import {
  createContext,
  use,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { getSettings, openUrl } from "../../core/api";
import { helpConfig } from "../../core/buildConfig";
import { track } from "../../core/usage";
import { t, useLanguage } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { searchInputProps } from "../../ui/searchInput";
import { ARG_TEXT, COMMAND_TEXT } from "../dashboard/commandText";
import { COMMANDS } from "../dashboard/triggers";
import { docsUrl } from "./docsLink";
import {
  searchTopics,
  segments,
  topicById,
  topicForSearch,
  topicIn,
  topicsFor,
  type HelpBlock,
  type HelpLine,
  type HelpTarget,
  type HelpTopic,
  type HelpTopicId,
} from "./topics";
import "./HelpCenter.css";

interface HelpCenterApi {
  /** Opens the help center, on `target` or the first topic; focus returns to the opener on close. */
  readonly open: (target?: HelpTarget) => void;
  /** The tour provider hands in how to start the tour, so its button here can start it. */
  readonly bindTour: (start: (() => void) | null) => void;
}

const HelpCenterContext = createContext<HelpCenterApi | null>(null);

export function useHelpCenter(): HelpCenterApi {
  const api = use(HelpCenterContext);
  if (api === null) throw new Error("useHelpCenter outside HelpCenterProvider");
  return api;
}

const COMMAND_NAMES = COMMANDS.map((command) => command.name);

/**
 * Help center (user guide), rendered once for the whole app: opens from the "?" menu, the native
 * Help menu, the settings and the contextual "?" links of the views. Content: `topics.ts`.
 */
export function HelpCenterProvider({ children }: { readonly children: ReactNode }) {
  const [target, setTarget] = useState<HelpTarget | null>(null);
  // Opening again while open (another "?" link) jumps to the new place.
  const [run, setRun] = useState(0);
  const tour = useRef<(() => void) | null>(null);

  const open = useCallback((next?: HelpTarget) => {
    track({ type: "help_center_opened" });
    setTarget(next ?? { topic: "intro" });
    setRun((count) => count + 1);
  }, []);
  const bindTour = useCallback((start: (() => void) | null) => {
    tour.current = start;
  }, []);
  const close = useCallback(() => {
    setTarget(null);
  }, []);
  const startTour = useCallback(() => {
    setTarget(null);
    tour.current?.();
  }, []);

  const value = useMemo<HelpCenterApi>(() => ({ open, bindTour }), [open, bindTour]);
  return (
    <HelpCenterContext value={value}>
      {children}
      {target !== null && (
        <HelpCenter key={run} target={target} onClose={close} onTour={startTour} />
      )}
    </HelpCenterContext>
  );
}

function HelpCenter({
  target,
  onClose,
  onTour,
}: {
  readonly target: HelpTarget;
  readonly onClose: () => void;
  readonly onTour: () => void;
}) {
  const language = useLanguage();
  const dialog = useRef<HTMLDialogElement>(null);
  const article = useRef<HTMLElement>(null);
  const ids = useId();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState<HelpTopicId>(target.topic);
  const [section, setSection] = useState<string | undefined>(target.section);
  // Narrow windows show either the topic list or one topic; a deep link opens the topic.
  const [pane, setPane] = useState<"list" | "article">(
    target.topic === "intro" && target.section === undefined ? "list" : "article",
  );

  // Only what the app mode has (#1369): direct mode lists no chat, autopilot or worker topics.
  // Until the settings answer, the help center shows no content rather than the other mode's.
  const mode = useOrchestrator();
  const orchestrator = mode ?? false;
  const topics = useMemo(() => topicsFor(orchestrator), [orchestrator]);
  const found = searchTopics(topics, query, t, COMMAND_NAMES);
  // A deep link may still name a topic of the other mode; it shows this mode's blocks of it.
  const topic = topicIn(topicById(active), orchestrator);
  // The matching web docs page (#745), opened in the browser by the app; no fetch from here.
  const docs = docsUrl(helpConfig.docsUrl, language, { topic: active, section });

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  // Usage statistics: the topic id only, never the search text.
  useEffect(() => {
    track({ type: "help_topic_opened", topic: active });
  }, [active]);

  // A section link scrolls its heading to the top, a new topic starts at its top.
  useEffect(() => {
    const body = article.current;
    if (body === null) return;
    const heading = section === undefined ? null : document.getElementById(`${ids}-${section}`);
    if (heading === null) body.scrollTop = 0;
    else heading.scrollIntoView({ block: "start" });
  }, [active, section, pane, ids, mode]);

  const show = (id: HelpTopicId) => {
    setActive(id);
    setSection(undefined);
    setPane("article");
    // Narrow layout: the article replaces the list, so focus moves to its heading.
    requestAnimationFrame(() => {
      document.getElementById(`${ids}-heading`)?.focus();
    });
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    // Handled here, so the views behind the help center do not also act on it.
    event.preventDefault();
    event.stopPropagation();
    onClose();
  };

  return (
    <dialog
      ref={dialog}
      className="guide"
      aria-labelledby={`${ids}-title`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      data-pane={pane}
      data-testid="guide"
    >
      <header className="guide__header" data-tauri-drag-region="deep" data-testid="guide-header">
        <h2 className="guide__title" id={`${ids}-title`} data-testid="guide-title">
          {t("guide.title")}
        </h2>
        <button
          type="button"
          className="guide__close"
          aria-label={t("guide.close")}
          title={t("guide.close")}
          onClick={onClose}
          data-testid="guide-close"
        >
          <Icon name="close" />
        </button>
      </header>

      {mode === null ? (
        <div className="guide__main" aria-busy="true" data-testid="guide-loading" />
      ) : (
        <div className="guide__main">
          <div className="guide__side">
            <div className="guide__search">
              <input
                type="search"
                {...searchInputProps}
                className="guide__input"
                value={query}
                placeholder={t("guide.search")}
                aria-label={t("guide.search")}
                aria-controls={`${ids}-topics`}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => {
                  const next = event.target.value;
                  setQuery(next);
                  setPane("list");
                  // While searching, the article shows a listed topic: the first hit, unless
                  // the shown one is still among them (#1125).
                  const shown = topicForSearch(
                    searchTopics(topics, next, t, COMMAND_NAMES),
                    active,
                    next,
                  );
                  if (shown !== active) {
                    setActive(shown);
                    setSection(undefined);
                  }
                }}
                data-testid="guide-search"
              />
            </div>
            <nav
              className="guide__nav"
              id={`${ids}-topics`}
              aria-label={t("guide.topics")}
              data-testid="guide-nav"
            >
              {found.length === 0 ? (
                <p className="guide__empty" role="status" data-testid="guide-empty">
                  {t("guide.empty", { query: query.trim() })}
                </p>
              ) : (
                <ul className="guide__topics" data-testid="guide-topics">
                  {found.map((entry) => (
                    <li key={entry.id}>
                      <button
                        type="button"
                        className="guide__topic"
                        aria-current={entry.id === active ? "page" : undefined}
                        onClick={() => {
                          show(entry.id);
                        }}
                        data-testid={`guide-topic-${entry.id}`}
                      >
                        {t(entry.title)}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </nav>
          </div>

          <article
            ref={article}
            className="guide__article"
            aria-labelledby={`${ids}-heading`}
            data-testid={`guide-article-${topic.id}`}
          >
            <button
              type="button"
              className="guide__back"
              onClick={() => {
                setPane("list");
              }}
              data-testid="guide-back"
            >
              <Icon name="back" />
              {t("guide.allTopics")}
            </button>
            <Topic topic={topic} ids={ids} onTour={onTour} />
            {docs !== "" && (
              <p className="guide__docs">
                <Button
                  variant="secondary"
                  title={t("guide.docsLinkHint")}
                  onClick={() => {
                    openUrl(docs).catch(() => {
                      // Logged by the api layer; the help stays open.
                    });
                  }}
                  data-testid="guide-docs"
                >
                  {t("guide.docsLink")}
                  <Icon name="external" />
                </Button>
              </p>
            )}
          </article>
        </div>
      )}
    </dialog>
  );
}

/**
 * Whether the app runs in orchestrator mode, read when the help center opens; `null` until the
 * settings answer, direct mode (the default) when they cannot be read.
 */
function useOrchestrator(): boolean | null {
  const [orchestrator, setOrchestrator] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setOrchestrator(settings.app_mode === "orchestrator");
      },
      () => {
        // Logged by the api layer; the help shows direct mode.
        if (live) setOrchestrator(false);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  return orchestrator;
}

function Topic({
  topic,
  ids,
  onTour,
}: {
  readonly topic: HelpTopic;
  readonly ids: string;
  readonly onTour: () => void;
}) {
  return (
    <>
      <h3 className="guide__heading" id={`${ids}-heading`} tabIndex={-1}>
        {t(topic.title)}
      </h3>
      {topic.blocks.map((block) => (
        <Block key={blockKey(block)} block={block} ids={ids} onTour={onTour} />
      ))}
    </>
  );
}

/** Each block names its own content, which is unique within a topic. */
function blockKey(block: HelpBlock): string {
  switch (block.kind) {
    case "p":
      return block.text;
    case "steps":
    case "list":
      return block.items[0]?.text ?? block.kind;
    case "section":
      return `section-${block.id}`;
    case "term":
      return `term-${block.label}`;
    case "label":
      return `label-${block.code}`;
    case "commands":
    case "tour":
      return block.kind;
  }
}

/** A text with the UI labels it names set apart, as they appear in the app. */
function Line({ line }: { readonly line: HelpLine }) {
  return (
    <>
      {segments(t(line.text), line.ui, t).map((segment) =>
        segment.ui ? (
          <strong key={segment.at} className="guide__ui">
            {segment.text}
          </strong>
        ) : (
          <span key={segment.at}>{segment.text}</span>
        ),
      )}
    </>
  );
}

function Block({
  block,
  ids,
  onTour,
}: {
  readonly block: HelpBlock;
  readonly ids: string;
  readonly onTour: () => void;
}) {
  switch (block.kind) {
    case "p":
      return (
        <p className="guide__p">
          <Line line={block} />
        </p>
      );
    case "steps":
    case "list": {
      const List = block.kind === "steps" ? "ol" : "ul";
      return (
        <List className={`guide__${block.kind}`}>
          {block.items.map((item) => (
            <li key={item.text}>
              <Line line={item} />
            </li>
          ))}
        </List>
      );
    }
    case "section":
      return (
        <h4
          className="guide__section"
          id={`${ids}-${block.id}`}
          data-testid={`guide-section-${block.id}`}
        >
          {t(block.heading)}
        </h4>
      );
    case "term":
      return (
        <dl className="guide__term">
          <dt className="guide__ui">{t(block.label)}</dt>
          <dd>
            <Line line={block} />
          </dd>
        </dl>
      );
    case "label":
      return (
        <dl className="guide__term">
          <dt>
            <code className="guide__code">{block.code}</code>
            <span className="guide__label-name">{t(block.name)}</span>
          </dt>
          <dd>{t(block.text)}</dd>
        </dl>
      );
    case "commands":
      return (
        <dl className="guide__commands" data-testid="guide-commands">
          {COMMANDS.map((command) => {
            const text = COMMAND_TEXT[command.name];
            return (
              <div key={command.name} className="guide__command">
                <dt>
                  <code className="guide__code">/{command.name}</code>
                  {command.arg !== null && (
                    <span className="guide__arg"> {t(ARG_TEXT[command.arg])}</span>
                  )}
                </dt>
                {text !== undefined && <dd>{t(text)}</dd>}
              </div>
            );
          })}
        </dl>
      );
    case "tour":
      return (
        <p className="guide__p">
          <Button variant="primary" onClick={onTour} data-testid="guide-tour">
            {t("guide.tourStart")}
          </Button>
        </p>
      );
  }
}
