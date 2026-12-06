# 0008 — Connections live in rooms; the rights of the room decide

- Status: accepted
- Date: 2026-12-06

## Context

Shared mailboxes, team mailboxes and personal ones are read by different circles of people. A connection owned by the person who created it could not be shared without copies or delegation.

## Decision

1. A connection lives in a room. Who may create it is the right to create connections in that room; who may operate it is the write right on the connection. The person who created it may always disconnect and remove it.
2. The field `owner` only records who created the connection; no rights follow from it.
3. A mailbox is connected at most once per tenant. Sharing happens through the rights of the room.
4. A connection stays with the Microsoft account of its first sign-in.

## Alternatives considered

- **Connections owned by persons:** sharing a mailbox would need copies or delegation.

## Consequences

Whoever can change the rights of a room widens the circle of readers of its mailboxes. Assigning profiles at a single room needs kernel 0.12; before that the right to connect holds in the whole tenant.
