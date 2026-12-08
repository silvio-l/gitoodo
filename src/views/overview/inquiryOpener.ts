// The one inquiry dialog (#2368) and its two ways in: the repository's menu in the sidebar and the
// "Draft a reply" button in the repository view's toolbar both call `openInquiry` with that
// repository; `InquiryHost` in the shell shows the dialog.

import { useSyncExternalStore } from "react";

/** The repository key the dialog starts with; `null` for the first one. */
export interface InquiryOpen {
  readonly repo: string | null;
}

let current: InquiryOpen | null = null;
const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) listener();
}

export function openInquiry(repo: string | null): void {
  current = { repo };
  emit();
}

export function closeInquiry(): void {
  current = null;
  emit();
}

function subscribeInquiry(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): InquiryOpen | null {
  return current;
}

export function useInquiryOpen(): InquiryOpen | null {
  return useSyncExternalStore(subscribeInquiry, snapshot, snapshot);
}
