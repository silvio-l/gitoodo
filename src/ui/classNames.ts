/** Joins a block class with optional extra classes of the view. */
export function join(base: string, extra: string | undefined): string {
  return extra === undefined || extra === "" ? base : `${base} ${extra}`;
}
