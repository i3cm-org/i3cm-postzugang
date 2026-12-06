# 0013 — Any mailbox the person can sign in to; a notice mail instead of proof or approval

- Status: accepted
- Date: 2026-12-06

## Context

Postzugang first bound a connection to the person's own address in i3cm. Teams also work with shared and functional mailboxes, and people hold mailboxes in several Microsoft directories.

## Decision

1. A person connects any number of mailboxes, from any Microsoft directory. The sign-in name need not be the address of their i3cm account. Renewing tokens of accounts from two directories in one tool is not yet proven (see [0011](0011-davmail-registration-at-microsoft.md)).
2. Aliases and shared mailboxes are no special cases. A shared mailbox is one more connection if its own account can sign in; there is no delegated access.
3. Whoever completes the sign-in at Microsoft holds access to the mailbox. Postzugang adds no proof of ownership and no approval by an administrator; the notice mail makes every connection visible in the mailbox (see [0005](0005-notice-mail-is-mandatory.md)).

## Alternatives considered

- **Binding to the address of the i3cm account:** excludes shared and functional mailboxes.
- **Proof by a code delivered into the mailbox:** one more step, while the sign-in already proves access.
- **Approval by an administrator per connection:** a bottleneck without more knowledge than the sign-in.
- **Sharing a connection with named persons:** replaced by the rights of the room (see [0008](0008-connections-live-in-rooms.md)).

## Consequences

Device code phishing remains an accepted risk: someone can try to make another person sign in. The notice mail shows it; the right to connect goes only to trusted people. Personal Microsoft accounts and delegated access are not supported.
