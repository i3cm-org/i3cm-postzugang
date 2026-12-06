# 0009 — Only confirmed drafts, only into the connection's mailbox

- Status: accepted
- Date: 2026-12-06

## Context

Agents and people prepare replies. Writing into a real mailbox must stay controlled, and the control that matters is at sending.

## Decision

1. The drone writes only drafts, never sends.
2. Every deposit carries a confirming account and a time of confirmation from `mail`; the drone refuses orders without them or with a confirmation older than seven days.
3. The target must be the mailbox that `mail` created for the connection. The drone writes exactly the confirmed bytes.
4. `mail` decides who may confirm, by the rights of the room: any account that may write the draft, a person or an agent. A draft sends nothing; a person sends it from their own program.

## Alternatives considered

- **Sending through Microsoft:** not in this version; the person sends from their own program. Sending is planned and will be a decision of its own (right `Mail.Send`, new consent).

## Consequences

A draft appears in the person's drafts folder and can be edited before sending. Deposits fail until the mailbox at `mail` exists.
