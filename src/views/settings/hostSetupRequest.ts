// A wish to set up a worker machine, handed from "Asked of me" to the hosts page (#919): the name
// an unknown `host:` label asks for, or the system an `os:` label needs. The hosts page takes it
// once when it opens and starts the assistant with it.

export interface HostSetupRequest {
  /** The name the new machine should get. */
  readonly name?: string;
  /** The system (`os:` value) the machine should run. */
  readonly os?: string;
}

let pending: HostSetupRequest | null = null;

/** Leaves a wish for the hosts page; the caller opens that page next. */
export function requestHostSetup(request: HostSetupRequest): void {
  pending = request;
}

/** The wish left for the hosts page, once; `null` without one. */
export function takeHostSetup(): HostSetupRequest | null {
  const request = pending;
  pending = null;
  return request;
}
