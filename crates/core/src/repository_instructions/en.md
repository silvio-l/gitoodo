## Test strategy

- Test contracts, material risks and regressions. Add a check when it protects behaviour that matters.
- Run fast unit tests first. Reserve expensive end-to-end tests for important flows or integration risks that smaller tests cannot cover.
- Cover each behaviour at the lowest suitable level and avoid duplicate coverage. Assert observable behaviour and public contracts instead of implementation details.
- Track suite runtimes and keep feedback fast. Mark flaky tests and fix their cause instead of rerunning until they pass.

## CI

- Run cheap checks before merging. Run expensive checks only where needed, after merging or on demand when appropriate.
- Scope jobs to changed paths. Documentation-only changes need neither a build nor the full test suite.
- Cache dependencies and reusable build outputs.
- Coalesce successive merges into a single run covering their cumulative changes.
- Report skipped checks as skipped. A skipped run must never appear to have passed.
- Give statuses clear names that identify the checks they represent.
