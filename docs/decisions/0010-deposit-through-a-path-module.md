# 0010 — Deposits through a separate path module, without silent fallback

- Status: planned
- Date: 2026-12-06

## Context

Depositing drafts is a flow of `mail`. Postzugang is one path among others to a mailbox. With kernel 0.12 the parts of a path move out of `mail`.

## Decision

1. The flow of a deposit stays in `mail`. A separate module for the IMAP path brings the workspace, the profile and the filter for the orders that go through Postzugang.
2. At start the drone checks which module offers the deposit and whether its profile is enough. If something is missing, depositing does not start and the drone says what to do.
3. The drone never falls back silently to the earlier path. A transition with both paths is only an explicit setting that the log names at start.

## Open

- Whether the path module can steer deposit orders into its own room (a placement rule or a filter hook on deposits of `mail`) is not yet proven; the safe fallback keeps the workspaces in `mail`.
- Not built: a field naming the path of each deposit, and rights of the path module's profile on deposits of `mail`.
- Point 3 (no silent fallback) is the design intent; it is not built yet.

## Alternatives considered

- **Keep both paths silently:** a wrong setup would look healthy while orders go the old way.

## Consequences

Upgrading to kernel 0.12 needs the path module to be active and the drone account to carry its profile.
