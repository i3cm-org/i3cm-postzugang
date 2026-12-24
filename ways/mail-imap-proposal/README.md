# mail-imap-proposal

The way module for depositing drafts over IMAP. It gives a drone what it needs to put confirmed drafts into the drafts folder of a mailbox: a profile and two lists. It has no types and no code. The deposit itself stays in the module `mail`.

Requires kernel 0.12.8 or later and the modules `base`, `dms` and `mail`. The drone of Postzugang uses it; Postzugang itself does not require it.

| Name | What it is |
|---|---|
| `mail-imap-proposal:depositor` | Profile for the account of the drone that deposits. Assign it **without a room**. It reads mailboxes and works on the deposits in the work room of `mail`. It reads no mail, attachment or document; the message to deposit comes with the order. |
| `@mail-imap-proposal:readyToDeposit` | Deposits of this way that are due. The drone takes them by lock. |
| `@mail-imap-proposal:mailboxesWithoutDraftsFolder` | Mailboxes reached over IMAP whose drafts folder the drone still has to find. |

If the module is not active or the profile is not assigned, no draft reaches the mailbox: it waits in `mail`.
