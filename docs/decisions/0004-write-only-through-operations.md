# 0004 — Objects of the module change only through operations

- Status: accepted
- Date: 2026-12-06

## Context

A connection carries states that must follow rules: a status changes only in certain steps, a mailbox ID is set once, a sign-in belongs to one connection. Direct writes through the generic API would bypass these rules.

## Decision

1. A hook refuses every direct create, change, delete, link and unlink on the objects of the module, for every identity except the module's own carrier.
2. People, administrators and the drone act only through operations. Each operation checks the caller and the state.
3. Write rights on connections only mark who may operate them.

## Alternatives considered

- **Rights alone:** cannot express state rules, and administrators would still be able to break them.

## Consequences

Every change has one place where it is checked. Tools that edit objects generically cannot change connections; they call the operations instead.
