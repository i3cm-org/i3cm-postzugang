# 0002 — Sign in by device code only

- Status: accepted
- Date: 2026-12-06

## Context

A person has to grant access to a mailbox without giving a password to i3cm. Microsoft accounts often use multi-factor sign-in.

## Decision

1. Every sign-in uses the device code flow. The person enters the code on Microsoft's own page and signs in there.
2. i3cm never sees a password. The link to Microsoft is fixed text, never taken from input.
3. The device code lives only in the sign-in object in the person's own room, and only while it is valid.

## Alternatives considered

- **Password sign-in through DavMail:** needs passwords in i3cm and fails with multi-factor sign-in.
- **Redirect flow with an own application at Microsoft:** needs a registered application per installation and a public callback address.

## Consequences

Device code phishing is possible: someone can try to make another person enter a code. The notice mail makes it visible (see [0005](0005-notice-mail-is-mandatory.md)); administrators give the right to connect only to trusted people. Microsoft recommends blocking the device code flow with Conditional Access; directories that do so need an exception, or no sign-in works.
