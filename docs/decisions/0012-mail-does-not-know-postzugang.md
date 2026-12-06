# 0012 — `mail` does not know Postzugang

- Status: accepted
- Date: 2026-12-06

## Context

`mail` holds mailboxes from several paths. If it depended on each path module, every new path would change `mail`.

## Decision

1. `postzugang` requires `mail`; `mail` does not require `postzugang`.
2. A mailbox at `mail` refers to its connection only by the connection's id as a plain string; the connection stores the id of its mailbox as a plain string. No typed reference links the two.
3. The drone is the only party that speaks to both modules.

## Alternatives considered

- **Typed references between connection and mailbox:** would make `mail` depend on the types of `postzugang`.

## Consequences

`mail` can be installed without Postzugang. Consistency between connection and mailbox is kept by the drone and by the rule that the mailbox id of a connection is set once.
