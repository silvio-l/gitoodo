// Test access build only (VITE_TEST_ACCESS=1, issue #188): WebKit does not expose `data-testid`
// to the macOS accessibility tree. Every test id is therefore mirrored into `aria-roledescription`
// (shown in place of the role) and into the DOM id, which desktop-control snapshots read.
const attr = "data-testid";
const mirrored = "aria-roledescription";

function mirror(el: Element): void {
  const testId = el.getAttribute(attr);
  if (testId === null) {
    return;
  }
  if (el.getAttribute(mirrored) !== testId) {
    el.setAttribute(mirrored, testId);
  }
  // Agent Desktop's snapshot reads the DOM id (the element's identifier), not the role description.
  // An id that the element already has (label association) is kept.
  if (el.id === "" || el.getAttribute("data-testid-id") !== null) {
    if (el.id !== testId) {
      el.id = testId;
    }
    el.setAttribute("data-testid-id", "");
  }
}

function mirrorTree(root: ParentNode): void {
  if (root instanceof Element) {
    mirror(root);
  }
  root.querySelectorAll(`[${attr}]`).forEach(mirror);
}

export function installTestAccess(): void {
  mirrorTree(document);
  new MutationObserver((records) => {
    for (const record of records) {
      if (record.type === "attributes" && record.target instanceof Element) {
        mirror(record.target);
      }
      record.addedNodes.forEach((node) => {
        if (node instanceof Element) {
          mirrorTree(node);
        }
      });
    }
  }).observe(document.body, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: [attr],
  });
}
