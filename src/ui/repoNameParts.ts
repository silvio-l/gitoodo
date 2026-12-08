// Where a long repository name may be cut (#1165). Names of one team often share their start
// (`customer-portal-backend-…-012`, `…-013`), so an ellipsis at the end hides exactly the part
// that tells them apart; and one short name may exist under several owners (`fixture/…-001`,
// `fixture-archive/…-001`), so an owner cut away makes them look the same. The name is split into
// the owner (with its slash), a middle that may shrink and a short tail that always stays visible.
// Pure, no React.

/** Longest tail kept whole; a longer last segment keeps only its last characters. */
const TAIL_MAX = 12;
/** Characters kept when the last segment is too long or the name has no separator. */
const TAIL_FALLBACK = 6;

/**
 * `[owner, middle, tail]`: `owner` is everything up to and with the last slash (empty without
 * one); `tail` is the last segment after `-`, `_` or `.` (with it), or the last characters, taken
 * from the name after the owner. Joined they give the name again.
 */
export function repoNameParts(name: string): readonly [string, string, string] {
  const slash = name.lastIndexOf("/");
  const owner = slash > 0 ? name.slice(0, slash + 1) : "";
  const rest = name.slice(owner.length);
  const cut = Math.max(rest.lastIndexOf("-"), rest.lastIndexOf("_"), rest.lastIndexOf("."));
  const segment = cut > 0 ? rest.length - cut : 0;
  const keep = segment > 1 && segment <= TAIL_MAX ? segment : TAIL_FALLBACK;
  if (rest.length <= keep * 2) return [owner, rest, ""];
  return [owner, rest.slice(0, rest.length - keep), rest.slice(rest.length - keep)];
}
