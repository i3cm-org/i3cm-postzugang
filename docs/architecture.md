# Architecture

Postzugang gives i3cm read access to Microsoft 365 mailboxes without ever putting a token into the kernel. This page explains how the parts fit together; the details are in the [developer reference](developer/README.md), the [operator guide](operator/README.md) and the [tenant administrator guide](tenant-admin/README.md).

```mermaid
flowchart LR
  subgraph Kernel["i3cm kernel"]
    PZ["Module postzugang<br/>connections, sign-ins, rights"]
    MAIL["Module mail<br/>mailboxes, fetched mails,<br/>deposit orders"]
  end
  subgraph Tenant["Stack of one tenant"]
    D["Drone i3cm-postzugang<br/>store with tokens (encrypted)"]
    S["Tool signin<br/>DavMail + runner"]
    W["Tool work<br/>DavMail + runner"]
    A["ausgang<br/>TLS by SNI, Microsoft only"]
  end
  MS["Microsoft 365<br/>sign-in, Graph"]
  UI["People<br/>UI or API"]
  UI -->|connect, signIn, disconnect| PZ
  D -->|drone account: operations| PZ
  D -->|drone account: import, deposit reports| MAIL
  D -->|runner HTTP, IMAP| S
  D -->|runner HTTP, IMAP| W
  S --> A
  W --> A
  A --> MS
```

## Parts

| Part | Task |
|---|---|
| Module `postzugang` | Runs inside the kernel as a WebAssembly component. Holds connections and sign-ins as objects, checks who may do what, and offers the operations. Never holds a token. |
| Drone `i3cm-postzugang` | A separate program, one per tenant. Talks to the kernel through its own account (the drone account). Carries out sign-ins, keeps the tokens encrypted in its store, fetches mails and writes confirmed drafts. |
| Tool `signin` | A container with DavMail in its unchanged image and the i3cm-runner as entry point. Runs DavMail only during a sign-in by device code. |
| Tool `work` | The same image. Runs DavMail with the stored tokens while mails are fetched or drafts are written; ends when idle. |
| `ausgang` | The only way out of the tools: passes TLS to the Microsoft sign-in and Graph names, recognised by SNI, without breaking it open. |
| Module `mail` | Not part of Postzugang. Holds one mailbox per connection with the fetched mails, and the deposit orders that accounts allowed to write the draft confirm. |

## Flows

**Connecting.** A person calls `connect` with room, address and start date. The module checks the right to the room, creates the connection and a sign-in in the person's own room. The drone picks up the sign-in, starts DavMail in `signin` and reports the device code; the person enters it at Microsoft. The drone retrieves the tokens, checks that the account is the address of the connection, stores the tokens, writes the notice mail into the inbox and reports completion. Only then is the connection "Connected".

**Mailbox at `mail`.** After the first sign-in the drone has `mail` create a mailbox for the connection and reports its ID to the module. The ID is set once.

**Fetching.** In every cycle the drone spends a slice of at most 30 seconds on fetching. It injects the tokens into `work`, reads the folders over IMAP (without trash, junk, drafts and outbox) and hands every new message to `mail` with an idempotency key made of connection, mailbox, folder, UIDVALIDITY and UID. It never sets, moves or deletes anything in the mailbox. Its progress per connection lies next to the store.

**Depositing.** `mail` hands the drone deposit orders that were confirmed there, by a person or an agent that may write the draft. The drone checks the connection, the confirmation and the target mailbox, writes exactly the confirmed bytes as a draft and reports `deposited`, `retry`, `failed` or `unclear`, the last three with a class and a code. `unclear` means that the draft may have been written; the drone never writes it a second time.

**Disconnecting and removing.** The drone deletes the tokens from its store and from `work`. Removing deletes the connection as well. Neither revokes the consent at Microsoft; people do that themselves.

## Boundaries of trust

- **Tokens only at the drone.** The store is encrypted with a key derived from a secret that only the drone reads. In the tools tokens exist only in memory and on a tmpfs while DavMail runs.
- **The runner has no authentication.** Its protection is the network: one stack per tenant, no published port, no address of the host in the tool network, no way out except through `ausgang`. See [Networks](operator/README.md#networks).
- **Writing only through operations.** A hook of the module refuses every direct write to its objects, for every identity except the module's own carrier.
- **The kernel decides rights.** The drone does not judge rights and relies on the kernel and on `mail` for who may connect, read and confirm.
- **Drone to kernel without TLS.** This path must stay inside the host or an internal network.

## Rights and the way module

- **Rights per room.** `connector` and the read profile of `mail` are assigned at a room; the mailbox at `mail` lives under the room of the connection. See [Rights per room](tenant-admin/README.md#rights-per-room).
- **Deposits through a way module.** The flow of a deposit stays in `mail`; the module `mail-imap-proposal` brings the profile and the lists for the drone that deposits. The drone checks its profiles before and during work and never falls back silently. See [decision 0010](decisions/0010-deposit-through-a-path-module.md).
