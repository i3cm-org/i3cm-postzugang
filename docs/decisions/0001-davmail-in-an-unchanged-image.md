# 0001 — Reach mailboxes through DavMail in an unchanged image

- Status: accepted
- Date: 2026-12-06

## Context

Microsoft 365 mailboxes need a modern sign-in (OAuth) and speak Graph or EWS, not plain IMAP. i3cm's `mail` module and the drone speak IMAP. Writing and maintaining an own client for Microsoft's interfaces is large and risky. Microsoft is retiring EWS in Exchange Online, so only the Graph path lasts.

## Decision

1. DavMail translates between IMAP and Microsoft 365, in its mode `O365Graph`. It runs in its unchanged upstream image, pinned by digest.
2. The i3cm-runner is the entry point of the container. The drone controls DavMail only through the runner's HTTP interface and talks IMAP to it.
3. Two containers per tenant: `signin` for sign-ins, `work` for fetching and depositing.

## Alternatives considered

- **Own Graph client in the drone:** a second mail stack to maintain, with its own sign-in and quirks.
- **Patched DavMail image:** every upstream release would need a rebuild and review.
- **Graph or IMAP with XOAUTH2 directly:** both need an own application registration at Microsoft (see [0011](0011-davmail-registration-at-microsoft.md)).
- **A headless desktop mail client as the tool:** a sign-in without a screen and an endpoint for the drone would need extra work.
- **DavMail as a permanently running container next to the drone:** tokens would stay in a long-lived process; the drone starts DavMail per task instead.

## Consequences

Upgrades of DavMail are a change of the digest. The runner has no authentication, so the network becomes the protection (see [0007](0007-network-protects-the-runner.md)). DavMail's behaviour, for example around the "read" flag, has to be checked at runtime.
