# 0007 — The network protects the runner

- Status: accepted
- Date: 2026-12-06

## Context

The i3cm-runner accepts every order without authentication. Whoever reaches it can execute commands in the tool and read token files.

## Decision

1. One stack per tenant; tenants share nothing.
2. The tools sit in an internal network without an address of the host and without a published port. Only the drone, the two tools and `ausgang` are in it.
3. The tools have no way out except `ausgang`, which passes TLS only to the Microsoft sign-in and Graph names, recognised by SNI, without breaking it open.
4. The drone runs as a container in this network, not as a process on the host.

## Alternatives considered

- **Authentication in the runner:** not available in the unchanged runner; the network would still be needed against DavMail's open IMAP port.

## Consequences

Operators must keep to the stack layout; the supplied check script tests it without contacting Microsoft. The path from the drone to the kernel has no TLS and must stay inside the host or an internal network.
