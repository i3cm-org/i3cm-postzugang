# 0006 — Fetching is read-only

- Status: accepted
- Date: 2026-12-06

## Context

People keep working in their mailbox with their usual programs. i3cm must not change what they see.

## Decision

1. The drone opens folders read-only and fetches without setting the "read" flag. It never moves or deletes messages.
2. The only writes into a mailbox are the notice mail and confirmed drafts.
3. Trash, junk, drafts and outbox are not fetched.
4. Every message carries an idempotency key; a repeated fetch creates no second object at `mail`.

## Alternatives considered

- **Move fetched mails into a folder:** visible to people and a write with each fetch.

## Consequences

Losing the fetch progress is no data loss: the drone looks again, `mail` rejects duplicates. That the "read" flag stays unchanged on a real Microsoft mailbox is checked at runtime, not only in tests.
