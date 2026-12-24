# Architecture decisions

Decisions that shape Postzugang, in the format of MADR (Markdown Architectural Decision Records). Each record states its context, the date it was recorded in this form, the decision, the alternatives considered and the consequences. A record is never rewritten in substance: a later decision supersedes it. `planned` marks a decision for a coming version that is not built yet.

`accepted` means decided and built. Behaviour of Microsoft (sign-in, renewal, the "read" flag) is proven against a replica until a run against a real mailbox; see *Known open points* in the [operator guide](../operator/README.md).

New records start from [the template](0000-template.md).

| Record | Decision | Status |
|---|---|---|
| [0001](0001-davmail-in-an-unchanged-image.md) | Reach mailboxes through DavMail in an unchanged image | accepted |
| [0002](0002-device-code-sign-in.md) | Sign in by device code only | accepted |
| [0003](0003-tokens-only-at-the-drone.md) | Tokens live only at the drone, encrypted | accepted |
| [0004](0004-write-only-through-operations.md) | Objects of the module change only through operations | accepted |
| [0005](0005-notice-mail-is-mandatory.md) | Every sign-in writes a notice mail into the mailbox | accepted |
| [0006](0006-read-only-fetching.md) | Fetching is read-only | accepted |
| [0007](0007-network-protects-the-runner.md) | The network protects the runner | accepted |
| [0008](0008-connections-live-in-rooms.md) | Connections live in rooms; the rights of the room decide | accepted |
| [0009](0009-confirmed-drafts-only.md) | Only confirmed drafts, only into the connection's mailbox | accepted |
| [0010](0010-deposit-through-a-path-module.md) | Deposits through a separate path module, without silent fallback | planned |
| [0011](0011-davmail-registration-at-microsoft.md) | Use DavMail's registration at Microsoft, with the narrowest scope | accepted |
| [0012](0012-mail-does-not-know-postzugang.md) | `mail` does not know Postzugang | accepted |
| [0013](0013-any-mailbox-the-person-can-sign-in-to.md) | Any mailbox the person can sign in to; a notice mail instead of proof or approval | accepted |
| [0014](0014-a-sign-in-is-its-own-object.md) | A sign-in is an object of its own, in the person's own room | accepted |
