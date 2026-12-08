// The one search field of the board and the repo page (#195, #492): "/" or Cmd/Ctrl+F focuses it
// from anywhere on the page, Escape clears it first (a second Escape goes on to the view), and
// the result count is announced politely while typing. Filtering itself stays with the view.

import { useEffect, useRef, type RefObject } from "react";
import { t } from "../i18n";
import { searchInputProps } from "./searchInput";
import { isTypingTarget, matchShortcut } from "./shortcuts";
import { useSingleKeys } from "./useSingleKeys";

const MOD = typeof navigator !== "undefined" && navigator.userAgent.includes("Mac") ? "⌘" : "Ctrl";

/** "/" or Cmd/Ctrl+F focuses and selects the field behind `input`; an open dialog that does not hold it owns the keys. */
export function useSearchFocusKey(input: RefObject<HTMLInputElement | null>) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const field = input.current;
      const dialogs = Array.from(document.querySelectorAll("dialog[open]"));
      if (dialogs.some((d) => field === null || !d.contains(field))) return;
      const typing = isTypingTarget(event.target);
      if (matchShortcut(event, "search", { mac: false, typing }) === null) return;
      event.preventDefault();
      field?.focus();
      field?.select();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [input]);
}

export function SearchField({
  value,
  onChange,
  label,
  placeholder,
  className,
  status,
  testId,
}: {
  readonly value: string;
  readonly onChange: (value: string) => void;
  /** Accessible name. */
  readonly label: string;
  readonly placeholder: string;
  readonly className?: string;
  /** Announced in a polite live region ("12 matches"); `null` announces nothing. */
  readonly status?: string | null;
  readonly testId: string;
}) {
  const input = useRef<HTMLInputElement>(null);
  const singleKeys = useSingleKeys();

  useSearchFocusKey(input);

  return (
    <>
      <input
        ref={input}
        type="search"
        {...searchInputProps}
        className={className}
        value={value}
        placeholder={placeholder}
        aria-label={label}
        title={t(singleKeys ? "dashSearch.shortcut" : "dashSearch.shortcutModOnly", { mod: MOD })}
        aria-keyshortcuts={singleKeys ? "/ Meta+F Control+F" : "Meta+F Control+F"}
        onChange={(event) => {
          onChange(event.target.value);
        }}
        onKeyDown={(event) => {
          const id = matchShortcut(event, "searchField", { mac: false, typing: true });
          if (id === null || value === "") return;
          // Clear first; a second Escape goes on to the view (e.g. leaves settings).
          event.preventDefault();
          event.stopPropagation();
          onChange("");
        }}
        data-testid={testId}
      />
      {status !== undefined && (
        <span className="visually-hidden" role="status" aria-live="polite">
          {status ?? ""}
        </span>
      )}
    </>
  );
}
