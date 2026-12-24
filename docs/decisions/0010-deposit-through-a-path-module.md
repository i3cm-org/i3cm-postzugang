# 0010 — Deposits through a separate path module, without silent fallback

- Status: accepted
- Date: 2026-12-06

## Context

Depositing drafts is a flow of `mail`. Postzugang is one path among others to a mailbox. The parts of a path therefore live outside `mail`, in a way module.

## Decision

1. The flow of a deposit stays in `mail`. A separate module for the IMAP path (`mail-imap-proposal`) brings the profile and the lists for the orders that go through Postzugang. The work room stays in `mail`, which puts the orders there.
2. Before and during work the drone checks whether its account holds the profile. If it is missing, the drone halts and says what to do.
3. The drone never falls back silently to the earlier path. Working without deposits is only an explicit setting (`PZ_DEPOSIT=off`) that the log names at start.

## Alternatives considered

- **Keep both paths silently:** a wrong setup would look healthy while orders go the old way.

## Consequences

Upgrading to version 0.3.0 needs the path module to be active and the drone account to carry its profile.
