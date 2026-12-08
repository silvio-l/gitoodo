import type { ButtonHTMLAttributes, MouseEvent, MouseEventHandler, Ref } from "react";
import { join } from "./classNames";
import { loadLock } from "./loadLock";

/**
 * The click handler of a busy button (#1599): swallows the click, including the default action, so
 * a submit button neither runs its handler again nor submits the form (Enter in a field clicks the
 * form's submit button, which ends here too).
 */
export function ignoreBusyClick(event: Pick<MouseEvent, "preventDefault">): void {
  event.preventDefault();
}

/**
 * The one button of the app (#489): `primary` is the single main action of an area, everything
 * else is `secondary`. Defaults to `type="button"` so it never submits a form by accident.
 *
 * `busy` marks a running action (#1599): the button looks and reads as unavailable
 * (`aria-disabled`) and ignores clicks, but stays focusable; `aria-busy` stays with the caller, as
 * only the pressed button of a group is busy. A `disabled` button
 * loses the focus in Chromium and WebView2 and leaves keyboard users on the page (#1158); use
 * `disabled` only for a button that is unavailable before anyone pressed it. Where the action
 * removes the button, `useFocusRescue` still hands the focus on.
 *
 * `locked` names why the action waits for data that still loads (#1692): the button reads as
 * unavailable the same way, ignores clicks and says the reason on hover and to screen readers.
 */
export function Button({
  variant,
  className,
  type = "button",
  ref,
  busy = false,
  locked = null,
  onClick,
  ...rest
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className"> & {
  readonly variant: "primary" | "secondary";
  readonly className?: string | undefined;
  readonly ref?: Ref<HTMLButtonElement> | undefined;
  readonly busy?: boolean | undefined;
  readonly locked?: string | null | undefined;
}) {
  const click: MouseEventHandler<HTMLButtonElement> | undefined =
    busy || locked !== null ? ignoreBusyClick : onClick;
  return (
    <button
      {...rest}
      {...(busy ? { "aria-disabled": true } : {})}
      {...(locked === null ? {} : loadLock(locked))}
      ref={ref}
      type={type}
      onClick={click}
      className={join(`button button--${variant}`, className)}
    />
  );
}
