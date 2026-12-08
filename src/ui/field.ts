/**
 * `aria-describedby` of a form field, the one pattern used app-wide: the hint and, while the field
 * is refused, the id of the error text that names why. The field sets `aria-invalid` alongside.
 */
export function fieldDescribedBy(
  hintId: string | undefined,
  errorId: string | undefined,
): string | undefined {
  const ids = [hintId, errorId].filter((id) => id !== undefined);
  return ids.length === 0 ? undefined : ids.join(" ");
}
