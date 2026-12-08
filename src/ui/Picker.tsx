// Identifier picker (#728): a type-ahead combobox for one value or chips for several, filled
// from the forge. Free entry is only the explicit escape hatch at the end of the list. Follows
// the ARIA combobox pattern (input with a listbox popup, active option by aria-activedescendant).

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { t, type MessageKey } from "../i18n";
import { join } from "./classNames";
import { Icon } from "./Icon";
import {
  customValue,
  filterOptions,
  groupOptions,
  initials,
  keyStep,
  normalizeLogin,
  normalizePlain,
  opensOnFocus,
  sameValue,
  type PickerGroup,
  type PickerOption,
} from "./pickerModel";
import "./Picker.css";

/** How an option looks: a person with an initial disc, a label with its colour, or plain. */
export type PickerLook = "person" | "label" | "plain";

const GROUP_TEXT: Readonly<Record<PickerGroup, MessageKey>> = {
  trusted: "picker.groupTrusted",
  account: "picker.groupAccount",
  collaborators: "picker.groupCollaborators",
  members: "picker.groupMembers",
  standard: "picker.groupStandard",
  labels: "picker.groupLabels",
  branches: "picker.groupBranches",
  owners: "picker.groupOwners",
  milestones: "picker.groupMilestones",
  repos: "picker.groupRepos",
  recent: "picker.groupRecent",
  search: "picker.groupSearch",
};

/** Delay before a typed query goes to the forge's user search. */
const SEARCH_DELAY_MS = 300;

export interface PickerProps {
  /** Id of the input; a `<label htmlFor>` names it. */
  readonly id: string;
  readonly testId: string;
  /** Accessible name when no visible label points at `id`. */
  readonly ariaLabel?: string | undefined;
  readonly describedBy?: string | undefined;
  readonly multiple?: boolean;
  readonly values: readonly string[];
  readonly onChange: (values: string[]) => void;
  readonly options: readonly PickerOption[];
  readonly look?: PickerLook;
  readonly loading?: boolean;
  readonly failed?: boolean;
  /**
   * Why the list is limited (a missing token scope): the popup shows one short line and keeps
   * this sentence as its tooltip, so the list stays in view.
   */
  readonly notice?: string | null;
  /** Remote search for queries of two or more characters; debounced here. */
  readonly onSearch?: ((query: string) => void) | undefined;
  readonly searching?: boolean;
  /** Offer "„xyz“ trotzdem übernehmen" for text that matches no option (default on). */
  readonly allowCustom?: boolean;
  /** Turns typed text into a value, `null` when the format is impossible. */
  readonly normalize?: (raw: string) => string | null;
  readonly placeholder?: string | undefined;
  /**
   * Locked, for example while an autosave runs (#1323): the input and the chip buttons stay
   * focusable (`aria-disabled`, read-only) so the keyboard keeps its place, but nothing changes.
   */
  readonly disabled?: boolean;
  readonly invalid?: boolean;
}

export function Picker({
  id,
  testId,
  ariaLabel,
  describedBy,
  multiple = false,
  values,
  onChange,
  options,
  look = "plain",
  loading = false,
  failed = false,
  notice = null,
  onSearch,
  searching = false,
  allowCustom = true,
  normalize,
  placeholder,
  disabled = false,
  invalid = false,
}: PickerProps) {
  const base = useId();
  const listId = `${base}-list`;
  const input = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const [said, setSaid] = useState("");

  const clean = normalize ?? (look === "person" ? normalizeLogin : normalizePlain);
  const list = filterOptions(options, query, values);
  const custom = allowCustom ? customValue(query, options, values, clean) : null;
  const count = list.length + (custom === null ? 0 : 1);
  const optionId = (index: number) => `${base}-opt-${String(index)}`;
  const shown = (value: string) => options.find((o) => o.value === value)?.label ?? value;

  // The search runs a moment after the last key, only for two or more characters.
  useEffect(() => {
    if (onSearch === undefined) return;
    const text = query.trim().replace(/^@/, "");
    if (Array.from(text).length < 2) return;
    const timer = window.setTimeout(() => {
      onSearch(text);
    }, SEARCH_DELAY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [query, onSearch]);

  const choose = (value: string) => {
    if (disabled) return;
    const next = multiple ? [...values, value] : [value];
    onChange(next);
    setSaid(t("picker.added", { value: shown(value) }));
    setQuery("");
    setActive(-1);
    if (!multiple) setOpen(false);
  };

  const remove = (value: string) => {
    if (disabled) return;
    onChange(values.filter((v) => v !== value));
    setSaid(t("picker.removed", { value: shown(value) }));
    input.current?.focus();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Tab") {
      setOpen(false);
      return;
    }
    // Locked: keys fall through, so Escape still reaches a surrounding dialog.
    if (disabled) return;
    const typed = query.trim().replace(/^@/, "");
    const step = keyStep(event.key, {
      open,
      active,
      options: list.length,
      custom: custom !== null,
      exact: list.findIndex((o) => sameValue(o.value, typed)),
      query,
      multiple,
      chosen: values.length,
    });
    if (step.kind === "none") return;
    // Handled here: a surrounding dialog neither closes nor sends.
    event.preventDefault();
    event.stopPropagation();
    switch (step.kind) {
      case "move":
        setOpen(true);
        setActive(step.active);
        return;
      case "pick": {
        const value = list[step.index]?.value ?? custom;
        if (value !== null) choose(value);
        return;
      }
      case "close":
        setOpen(false);
        setActive(-1);
        return;
      case "clear":
        setQuery("");
        return;
      case "removeLast": {
        const last = values.at(-1);
        if (last !== undefined) remove(last);
        return;
      }
      case "hold":
        setOpen(true);
        return;
    }
  };

  const status = (() => {
    if (!open) return "";
    if (loading && list.length === 0) return t("picker.loading");
    if (count === 0) return t(query.trim() === "" ? "picker.none" : "picker.empty");
    return t("picker.count", { count });
  })();

  const showPopup = open && !disabled;
  const groups = groupOptions(list);
  const single = !multiple ? values[0] : undefined;

  return (
    <div
      className={["picker", disabled ? "picker--disabled" : "", invalid ? "picker--invalid" : ""]
        .filter(Boolean)
        .join(" ")}
      data-testid={testId}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) {
          setOpen(false);
          setActive(-1);
        }
      }}
    >
      <div
        className="picker__field"
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) {
            event.preventDefault();
            input.current?.focus();
            setOpen(true);
          }
        }}
      >
        {values.length > 0 && (
          <ul className="picker__chips" aria-label={t("picker.selected")}>
            {values.map((value) => {
              const option = options.find((o) => o.value === value);
              const text = option?.label ?? value;
              return (
                <li key={value} className="picker__chip" data-testid={`${testId}-chip-${value}`}>
                  <Mark look={look} value={value} option={option} />
                  <bdi className="picker__chip-text" dir="ltr">
                    {look === "person" ? `@${text}` : text}
                  </bdi>
                  <button
                    type="button"
                    className="picker__chip-remove"
                    aria-disabled={disabled || undefined}
                    aria-label={t("picker.remove", { value: text })}
                    title={t("picker.remove", { value: text })}
                    onClick={() => {
                      remove(value);
                    }}
                    data-testid={`${testId}-remove-${value}`}
                  >
                    <Icon name="close" />
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        <input
          ref={input}
          id={id}
          className="picker__input"
          type="text"
          role="combobox"
          dir="auto"
          autoComplete="off"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          aria-label={ariaLabel}
          aria-describedby={describedBy}
          aria-invalid={invalid}
          aria-expanded={showPopup}
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={showPopup && active >= 0 ? optionId(active) : undefined}
          placeholder={single === undefined ? placeholder : undefined}
          value={query}
          readOnly={disabled}
          aria-disabled={disabled || undefined}
          onFocus={() => {
            if (opensOnFocus(document.documentElement.dataset["modality"])) setOpen(true);
          }}
          onClick={() => {
            setOpen(true);
          }}
          onChange={(event) => {
            setQuery(event.target.value);
            setSaid("");
            setOpen(true);
            setActive(-1);
          }}
          onKeyDown={onKeyDown}
          data-testid={`${testId}-input`}
        />
      </div>
      <div className="picker__popup" hidden={!showPopup} data-testid={`${testId}-popup`}>
        <div
          className="picker__list"
          id={listId}
          role="listbox"
          data-testid={`${testId}-list`}
          aria-label={ariaLabel}
          aria-multiselectable={multiple || undefined}
        >
          {groups.map((group) => (
            <div
              key={group.group}
              role="group"
              aria-labelledby={`${base}-g-${group.group}`}
              data-testid={`${testId}-group-${group.group}`}
            >
              <div className="picker__group" id={`${base}-g-${group.group}`} role="presentation">
                {t(GROUP_TEXT[group.group])}
              </div>
              {group.items.map(({ option, index }) => (
                <div
                  key={option.value}
                  id={optionId(index)}
                  role="option"
                  aria-selected={index === active}
                  className={join(
                    "picker__option",
                    index === active ? "picker__option--active" : undefined,
                  )}
                  onMouseDown={(event) => {
                    event.preventDefault();
                  }}
                  onMouseMove={() => {
                    if (index !== active) setActive(index);
                  }}
                  onClick={() => {
                    choose(option.value);
                  }}
                  data-testid={`${testId}-option-${option.value}`}
                >
                  <Mark look={look} value={option.value} option={option} />
                  <bdi className="picker__value" dir="ltr">
                    {look === "person"
                      ? `@${option.label ?? option.value}`
                      : (option.label ?? option.value)}
                  </bdi>
                  {option.name !== undefined && option.name !== null && (
                    <span className="picker__name">{option.name}</span>
                  )}
                </div>
              ))}
            </div>
          ))}
          {custom !== null && (
            <div
              id={optionId(list.length)}
              role="option"
              aria-selected={active === list.length}
              aria-describedby={`${base}-custom-hint`}
              className={join(
                "picker__option picker__option--custom",
                active === list.length ? "picker__option--active" : undefined,
              )}
              onMouseDown={(event) => {
                event.preventDefault();
              }}
              onMouseMove={() => {
                if (active !== list.length) setActive(list.length);
              }}
              onClick={() => {
                choose(custom);
              }}
              data-testid={`${testId}-custom`}
            >
              <Icon name="plus" />
              <span>
                {t("picker.custom", { value: custom })}
                <span className="picker__name" id={`${base}-custom-hint`}>
                  {t("picker.customHint")}
                </span>
              </span>
            </div>
          )}
        </div>
        {loading && list.length === 0 && (
          <p className="picker__state" data-testid={`${testId}-loading`}>
            {t("picker.loading")}
          </p>
        )}
        {searching && (
          <p className="picker__state" data-testid={`${testId}-searching`}>
            {t("picker.searching")}
          </p>
        )}
        {!loading && !searching && count === 0 && (
          <p className="picker__state" data-testid={`${testId}-empty`}>
            {t(query.trim() === "" ? "picker.none" : "picker.empty")}
          </p>
        )}
        {failed && (
          <p className="picker__state picker__state--problem" data-testid={`${testId}-failed`}>
            {t("picker.failed")}
          </p>
        )}
        {/* One short line; the full reason is the tooltip and is read out (#943). */}
        {notice !== null && (
          <p
            className="picker__state picker__state--notice"
            title={notice}
            data-testid={`${testId}-notice`}
          >
            <span aria-hidden="true">{t("picker.limitedShort")}</span>
            <span className="visually-hidden">{notice}</span>
          </p>
        )}
        {onSearch !== undefined && query.trim() === "" && (
          <p className="picker__state">{t("picker.searchHint")}</p>
        )}
      </div>
      <p className="visually-hidden" role="status" aria-live="polite">
        {said !== "" ? `${said}. ${status}` : status}
      </p>
    </div>
  );
}

function Mark({
  look,
  value,
  option,
}: {
  readonly look: PickerLook;
  readonly value: string;
  readonly option: PickerOption | undefined;
}) {
  if (look === "person") {
    return (
      <span className="picker__avatar" aria-hidden="true">
        {initials(value, option?.name)}
      </span>
    );
  }
  if (look === "label" && option?.color) {
    return (
      <span
        className="picker__swatch"
        aria-hidden="true"
        style={{ backgroundColor: `#${option.color}` }}
      />
    );
  }
  return null;
}
