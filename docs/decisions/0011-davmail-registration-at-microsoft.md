# 0011 — Use DavMail's registration at Microsoft, with the narrowest scope

- Status: accepted
- Date: 2026-12-06

## Context

A sign-in at Microsoft needs a registered application. Registering an own application means a registration per installation or a publisher verification, and an administrator consent in many directories.

## Decision

1. Postzugang uses the public registration of DavMail. In the consent dialog Microsoft names the application **DavMail**.
2. The requested scope is `openid profile offline_access Mail.ReadWrite`: the mails of the signed-in mailbox, no sending. Sending is planned; it adds `Mail.Send` and needs a new consent.
3. The drone refuses a sign-in if Microsoft grants other scopes than requested (apart from `email`) or a scope for shared mailboxes.
4. Sign-ins go through the common endpoint `organizations`, so the directory follows from the sign-in and any Microsoft directory can be used. Personal Microsoft accounts are not supported.

## Alternatives considered

- **Own application registration:** a registration and consent effort per installation; no gain in rights.
- **A fixed directory per tenant:** a tenant could not connect mailboxes from several directories.

## Consequences

People must be told that the dialog says "DavMail". A directory that blocks user consent for unknown applications needs its administrators to allow DavMail. `Mail.ReadWrite` is broader than read-only fetching needs, because drafts and the notice mail are written; the drone itself limits what it writes.

Postzugang depends on a registration it does not control: its publisher or Microsoft can change, throttle or block it, and then no sign-in works anywhere. The way out is an own registration, set through DavMail's setting `davmail.oauth.clientId` without a change of code. The drone never uses the client id itself; it checks the signed-in account from the claims that DavMail logs, without an own call to Microsoft. It is not known whether DavMail's registration has a verified publisher. Renewing tokens of accounts from two directories in the same `work` is not yet proven.
