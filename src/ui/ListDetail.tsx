import { useRef, type ReactNode } from "react";
import { t } from "../i18n";
import { PaneSplitter, usePaneWidth } from "./PaneSplitter";
import { PANE_MIN } from "./paneWidth";
import "./ListDetail.css";

/** List width until the user drags the divider: `[default, wide size class]`. */
const LIST_DEFAULT = { regular: [380, 440], narrow: [300, 340] } as const;

/**
 * List and detail side by side (#491, #493): the shared frame of every drill-down from the
 * expanded size class up. Each pane scrolls on its own; the list keeps a calm, readable width and
 * the detail takes the rest. The divider between them can be dragged; each frame (`widthId`)
 * keeps its own width across restarts. Below that size the views push the detail over the list
 * instead.
 *
 * `narrow` suits lists of short entries such as the settings sections; `wide` follows the
 * shell's wide size class. `listHidden` folds the list away so a long detail page takes the whole
 * width (#1343); the detail stays mounted, so its state survives folding and unfolding.
 */
export function ListDetail({
  list,
  detail,
  testId,
  widthId,
  narrow = false,
  wide = false,
  listHidden = false,
}: {
  readonly list: ReactNode;
  readonly detail: ReactNode;
  /** Root test id; the panes get `-list` and `-detail`. */
  readonly testId: string;
  /** Storage id of the list width. */
  readonly widthId: string;
  readonly narrow?: boolean;
  readonly wide?: boolean;
  readonly listHidden?: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const pane = usePaneWidth({
    id: widthId,
    container: root,
    defaultWidth: LIST_DEFAULT[narrow ? "narrow" : "regular"][wide ? 1 : 0],
    min: PANE_MIN.list,
    restMin: PANE_MIN.detail,
  });
  const listId = `${testId}-list`;
  return (
    <div
      className="list-detail"
      style={{
        gridTemplateColumns: listHidden
          ? "minmax(0, 1fr)"
          : `${String(pane.width)}px 1px minmax(0, 1fr)`,
      }}
      data-testid={testId}
      ref={root}
    >
      <div className="list-detail__list" id={listId} data-testid={listId} hidden={listHidden}>
        {list}
      </div>
      {!listHidden && (
        <PaneSplitter
          pane={pane}
          label={t("shell.resizeList")}
          controls={listId}
          testId="listdetail-splitter"
        />
      )}
      <div className="list-detail__detail" data-testid={`${testId}-detail`}>
        {detail}
      </div>
    </div>
  );
}
