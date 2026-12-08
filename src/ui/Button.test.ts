import { createElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { Button, ignoreBusyClick } from "./Button";

const props = (element: ReactElement): { readonly onClick?: unknown } =>
  element.props as { readonly onClick?: unknown };

describe("busy button (#1599)", () => {
  it("reads as unavailable but stays focusable: aria-disabled, never disabled", () => {
    const html = renderToStaticMarkup(
      createElement(Button, { variant: "primary", busy: true }, "Save"),
    );
    expect(html).toContain('aria-disabled="true"');
    expect(html).not.toContain('disabled=""');
  });

  it("swallows clicks while busy and passes them on otherwise", () => {
    const onClick = () => undefined;
    expect(props(Button({ variant: "secondary", busy: true, onClick })).onClick).toBe(
      ignoreBusyClick,
    );
    expect(props(Button({ variant: "secondary", onClick })).onClick).toBe(onClick);
    let prevented = false;
    ignoreBusyClick({
      preventDefault: () => {
        prevented = true;
      },
    });
    // A busy submit button submits nothing, not even by Enter in a field.
    expect(prevented).toBe(true);
  });

  it("leaves a button that is not busy as the caller built it", () => {
    const html = renderToStaticMarkup(
      createElement(Button, { variant: "primary", disabled: true }, "Save"),
    );
    expect(html).toContain('disabled=""');
    expect(html).not.toContain("aria-disabled");
  });
});
