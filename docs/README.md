# Postzugang

This documentation is also available in German, for the user, administrator and operator guides: [de/README.md](de/README.md).

Postzugang connects Microsoft 365 mailboxes to i3cm. A connection lives in a room. The drone fetches the mails of the mailbox read-only into the `mail` module. The `mail` module can deposit drafts in the mailbox. Every deposit is confirmed beforehand in `mail` by an account that may write the draft, a person or an agent; a draft sends nothing.

This documentation describes what is built: the module `postzugang` in version 0.10.0, the way module `mail-imap-proposal` in version 0.1.0 and the drone `i3cm-postzugang` in version 0.5.0. They need kernel 0.13.0-alpha.2 or later.

| You want to | Read |
|---|---|
| Understand how the parts fit together | [architecture.md](architecture.md), then [decisions/](decisions/README.md) for why |
| Connect a mailbox, sign in again, disconnect | [user/README.md](user/README.md) |
| Set up the module in a tenant, give rights, know the risks | [tenant-admin/README.md](tenant-admin/README.md) |
| Run the drone and its tools | [operator/README.md](operator/README.md), [operator/configuration.md](operator/configuration.md) |
| Look up types, operations and the interfaces of the drone | [developer/README.md](developer/README.md) |

## Scope

- **Connections in rooms.** Whoever may create connections in a room connects any mailbox there for which the sign-in at Microsoft succeeds. The rights of the room govern who sees the connection and the mails.
- **Any number of mailboxes.** A person can connect several mailboxes. The address of the mailbox need not be the address of their i3cm account.
- **Any Microsoft directory.** A tenant is not bound to one directory. Renewing tokens of accounts from two directories in the same tool is not yet proven. Personal Microsoft accounts do not work.
- **A mailbox at most once per tenant.** Whoever wants to share a mailbox with others does so through the rights of the room.
- **Fetching mails.** The drone reads the folders of the mailbox and hands every message to `mail`. In the mailbox it sets, moves and deletes nothing.
- **Depositing drafts.** Only into the mailbox that `mail` created for the connection, and only after it was confirmed in `mail`.
- **Notice mail.** After every sign-in the drone puts a message into the inbox of the mailbox. Without it no connection becomes "Connected".
- **Planned:** sending through Microsoft. It will need the additional right `Mail.Send` and a new consent of each person.
- **Not included:** access through a delegated account, personal Microsoft accounts, writing to the mailbox other than drafts and the notice mail.

## Layout

| Folder | For whom |
|---|---|
| [user/](user/README.md) | People who connect mailboxes |
| [tenant-admin/](tenant-admin/README.md) | Administrators of an i3cm tenant |
| [operator/](operator/README.md) | Operators of the drone and its containers |
| [developer/](developer/README.md) | Developers of modules and drones, reviewers |
| [decisions/](decisions/README.md) | Architecture decisions |
| [de/](de/README.md) | German version of the user, administrator and operator guides |
