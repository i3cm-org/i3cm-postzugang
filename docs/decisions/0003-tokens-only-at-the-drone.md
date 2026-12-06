# 0003 — Tokens live only at the drone, encrypted

- Status: accepted
- Date: 2026-12-06

## Context

Tokens give full access to a mailbox. The kernel is read by many identities, backed up and inspected.

## Decision

1. The only permanent place for tokens is the store of the drone: one file, encrypted with AES-256-GCM under a key derived (HKDF-SHA256) from a secret that only the drone reads.
2. The kernel holds connections and sign-ins, never tokens.
3. In the tools tokens exist only in memory and on a tmpfs while DavMail runs. The drone hands them over in the script of a runner order, which is acceptable only inside the closed network of the tenant (see [0007](0007-network-protects-the-runner.md)). It retrieves renewed tokens and removes them on disconnect.
4. The volume of the drone is excluded from backups and snapshots. Signing in again is the normal way back after a loss.

## Alternatives considered

- **Tokens as secret attributes in the kernel:** every backup and every reader with enough rights would reach them.

## Consequences

A backup of the kernel contains no tokens. Losing the store means everyone signs in again. A leak of store and secret together exposes all tokens; the operator guide describes the response.
