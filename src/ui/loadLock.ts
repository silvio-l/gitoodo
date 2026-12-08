// An action whose data still loads (#1692, docs/startup.md): it stays in place and focusable but
// reads as unavailable and says why ("Still loading …") on hover and to screen readers, instead
// of failing with an error when pressed. The caller leaves out the click while it is locked.

/** The attributes of a locked control. */
export interface LoadLockProps {
  readonly "aria-disabled": true;
  readonly "aria-description": string;
  readonly title: string;
  readonly "data-locked": true;
}

/** `reason` as the control's tooltip (after its `label`, where it has none) and description. */
export function loadLock(reason: string, label?: string): LoadLockProps {
  return {
    "aria-disabled": true,
    "aria-description": reason,
    title: label === undefined ? reason : `${label}: ${reason}`,
    "data-locked": true,
  };
}
