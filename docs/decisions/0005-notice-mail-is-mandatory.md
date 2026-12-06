# 0005 — Every sign-in writes a notice mail into the mailbox

- Status: accepted
- Date: 2026-12-06

## Context

Whoever connects a mailbox may not be its owner. The owner must be able to notice that a tenant reads the mailbox.

## Decision

1. After every successful sign-in the drone puts a message into the inbox of the mailbox. It names the tenant, the room and the requesting person.
2. Without this message no connection becomes connected. If it fails at the first sign-in, the drone discards the tokens; at a repeated sign-in it restores the previous entry.

## Alternatives considered

- **Notice inside i3cm only:** the owner of the mailbox may have no access to i3cm.
- **Proof of ownership or approval by an administrator before connecting:** more steps for every connection, while the person who can complete the sign-in at Microsoft already holds access to the mailbox. The notice mail replaces both.
- **Special handling for aliases and shared mailboxes:** not needed; whatever account completes the sign-in is the mailbox that gets the notice.

## Consequences

The mailbox receives one message per sign-in. Abuse becomes visible, though not prevented.
