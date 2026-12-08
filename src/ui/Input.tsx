import type { InputHTMLAttributes, Ref } from "react";
import { join } from "./classNames";
import "./blocks.css";

/** Single-line text field (#489); `mono` for paths, tokens and commands. */
export function Input({
  mono = false,
  className,
  ref,
  ...rest
}: Omit<InputHTMLAttributes<HTMLInputElement>, "className"> & {
  readonly mono?: boolean;
  readonly className?: string | undefined;
  readonly ref?: Ref<HTMLInputElement> | undefined;
}) {
  return (
    <input {...rest} ref={ref} className={join(mono ? "input input--mono" : "input", className)} />
  );
}
