import { useEffect, useState } from "react";
import { m } from "./texts";

/** One package of `licenses.json` (written by scripts/mobile-licenses.mjs). */
interface LicencedPackage {
  readonly name: string;
  readonly version: string;
  readonly kind: "crate" | "npm" | "maven";
  readonly license: string;
  readonly url: string;
  /** Indexes into the file's `texts`. */
  readonly texts: readonly number[];
}

export interface LicenceList {
  readonly packages: readonly LicencedPackage[];
  readonly texts: readonly string[];
}

/** The third-party code the app ships and its licences (docs/mobile.md, "Licences"). The list is
 *  a separate chunk, loaded only when opened. */
export function Licences({
  titleId,
  onBack,
}: {
  /** The sheet's label: the dialog is named by this view's heading. */
  readonly titleId: string;
  readonly onBack: () => void;
}) {
  const [list, setList] = useState<LicenceList | null>(null);
  useEffect(() => {
    let live = true;
    void import("./licenses.json").then((module) => {
      if (live) setList(module.default as LicenceList);
    });
    return () => {
      live = false;
    };
  }, []);
  return (
    <>
      <div className="m-bar">
        <h2 className="m-subtitle" id={titleId}>
          {m("licences")}
        </h2>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-licences-back"
          onClick={onBack}
        >
          {m("back")}
        </button>
      </div>
      <p className="m-muted m-small">{m("licencesHint")}</p>
      {list === null ? (
        <div
          className="m-skeleton"
          role="status"
          aria-label={m("loading")}
          data-testid="mobile-licences-loading"
        >
          <div className="m-skeleton-row" aria-hidden="true">
            <span />
            <span />
          </div>
        </div>
      ) : (
        <ul className="m-licences">
          {list.packages.map((pkg) => (
            <li key={`${pkg.kind}:${pkg.name}@${pkg.version}`}>
              <details className="m-licence">
                <summary data-testid="mobile-licence">
                  <span className="m-licence-name">
                    {pkg.name} {pkg.version}
                  </span>
                  <span className="m-muted m-small">{pkg.license}</span>
                </summary>
                <p className="m-small m-licence-url">{pkg.url}</p>
                {pkg.texts.map((index) => (
                  <pre key={index} className="m-licence-text">
                    {list.texts[index]}
                  </pre>
                ))}
              </details>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
