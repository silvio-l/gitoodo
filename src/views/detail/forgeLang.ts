// The language of the fixed lines the app posts on an issue (#980): the setting "Language on the
// forge" with the repo's override, resolved by the core. When the core cannot answer, the lines
// keep the app language, as before.

import { forgeLocale } from "../../core/api";
import { LANGS, lang, type Lang } from "../../i18n";

/** The language Gitoodo writes in on the issue `item` with `title` and `body`. */
export async function forgeLang(
  item: { readonly account: string; readonly repo: string },
  title: string,
  body: string,
): Promise<Lang> {
  try {
    const locale = await forgeLocale(item.account, item.repo, `${title}\n\n${body}`);
    return LANGS.find((l) => l === locale) ?? lang;
  } catch {
    return lang;
  }
}
