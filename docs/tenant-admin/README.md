# Postzugang for tenant administrators

This document is for people who administer an i3cm tenant. It describes prerequisites, setup, rights and residual risks.

## Terms

- **Drone:** a separate program next to the kernel. It talks to the kernel through an account of its own (the drone account). Here it carries out the sign-ins, keeps the tokens, fetches mails and deposits drafts.
- **Tool:** a container that the drone starts and stops for a task. Here there are two, with DavMail.
- **Carrier:** the internal account with which a module writes its objects. Here `postzugang:system`.
- **Hook:** a check of the module that the kernel calls before a write and that can refuse it.
- **Room of the connection:** the room that the person names in `connect`. Its rights decide who sees and operates the connection.
- **The person's own room:** one room per person in the module. It holds only their sign-ins with the device code.
- **`move`:** the order to the kernel to move an object into another room.

## Prerequisites

- **Module `mail`.** The module `postzugang` requires `base` and `mail`. `mail` also runs without `postzugang`. `mail` must offer the operation `createConnectionMailbox`.
- **Accounts of organisations.** Every mailbox belongs to a Microsoft 365 account of an organisation. Any directory works; renewing tokens of accounts from two directories in the same tool is not yet proven. The drone refuses personal Microsoft accounts.
- **Supported addresses.** See [Unsupported addresses](#unsupported-addresses).
- **Consent at Microsoft.** People consent to the application DavMail during the sign-in. Depending on the settings of the respective Microsoft directory, its administration has to allow this consent.
- **Device code flow allowed.** Microsoft recommends blocking the device code flow with Conditional Access, and many directories do. Where it is blocked, no sign-in works until the directory's administration makes an exception.
- **One drone.** The operator provides one drone with its two tools for the tenant (see [operator guide](../operator/README.md)).

## Setup

1. **Activate the module.** Activate `mail` and then `postzugang`. On activation the module creates its settings object (`postzugang:Config`).
2. **Create the drone account.** Create a drone account. Assign it three profiles:
   - `postzugang:signer`;
   - `mail:depositor` for depositing drafts;
   - `mail:importer` for fetching the mails.

   Give the token of the account only to the operator of the drone.
3. **Name the drone.** As an administrator, call the operation `setDrone` with the ID of the drone account: `setDrone {"account": "<ID>"}`. Only reports of this one account count. A second account with `signer` reports nothing.
4. **Authorise people.** Every person who is to connect mailboxes needs three profiles:
   - `postzugang:connector`: create, read and operate connections;
   - `postzugang:owner`: read their own sign-ins and the device code;
   - the read profile of the `mail` module for mailboxes (see the documentation of the `mail` module). Before kernel 0.12, `mail` enters the person who created the connection as reader.
5. **Choose the room.** Decide which mailbox lives in which room. The room must hang in the room tree (with a parent room). Whoever has rights to the room reads the mails of every mailbox connected there.

Without a named drone, `connect` and `signIn` refuse with `pz.no_drone`.

### The settings (`postzugang:Config`)

There is exactly one settings object per tenant.

| Field | Meaning | Who sets it |
|---|---|---|
| `drone` | The drone account whose reports count. | The administrators with `setDrone`. |
| `msTenant` | No meaning. The field stays readable, but is no longer set and no longer checked. | Nobody. |

Nobody writes the object directly. You can repeat `setDrone`, for example after replacing the drone account.

### Upgrading from version 0.1.0

Version 0.1.0 kept every connection in the room of the person who created it. On update the module takes over existing connections:

- They stay in the person's own room. The person keeps reading them there with the profile `owner`.
- `importSince` becomes the time of the update. So the drone fetches only mails from the update on.
- The entries of the drone stay valid. Nobody has to sign in again.
- In the next cycle the drone has `mail` create the mailbox and starts fetching.
- The drone account needs the profile `mail:importer` for this. Assign it before the update.

## Rights and profiles

| Profile | For whom | What it allows |
|---|---|---|
| `postzugang:connector` | People | `create`, `read` and `write` on connections, `read` on rooms. Whoever has it creates connections, reads them and operates them through the operations. Whoever created a connection may disconnect and remove it, even without this profile. |
| `postzugang:owner` | People | Reads what lives in the person's own room in the module: their sign-ins and connections from version 0.1.0. The name has stayed; it now means "has requested". |
| `postzugang:admin` | Administrators | Reads all connections in all rooms, all sign-ins and the settings. May call `setDrone`, `remove` and `forceRemove`. Whoever administers the tenant (`base:admin`) counts as well. |
| `postzugang:signer` | The drone account | Reads all connections, sign-ins and settings. Reports only through operations. Reads no rooms and no accounts. |
| `postzugang:keeper` | The carrier of the module (`postzugang:system`) | Writes all objects of the module, connections in every room. No human and no drone receives this profile. |

Principles:

- **Writing happens only through operations.** A hook refuses every direct create, change, delete, link and unlink on the objects of the module. This holds for every identity except the carrier, including the administrators and people with `connector`. The code is `pz.write_via_operations`.
- **The right to the room decides.** `connect` asks the kernel whether the calling person may create connections in the named room (`create`). `signIn`, `disconnect` and `remove` ask whether they may write the connection (`write`). In addition, `disconnect` and `remove` are always open to the person who created the connection. The write right only marks who may operate. The hook still does not allow direct writing.
- **Sign-ins stay private.** The sign-in with the device code lives in the own room of the person who started it. `connect` and `signIn` create this room on the first call. Other readers of the room of the connection do not see the code.
- **The field `owner` of the connection** names who created it. No rights follow from it.
- **The profile `admin` carries a write right on the settings.** It only marks who administers.

### Transition: before and from kernel 0.12

Assigning a profile at a single room is planned for kernel 0.12.

**Before kernel 0.12:**

- `connector` holds in the whole tenant. Whoever has the profile creates connections in every room and sees and operates all connections of the tenant.
- Therefore give `connector` only to people whom you trust with all connected mailboxes.
- The mailboxes live at `mail` in the room of the `mail` module. `mail` governs who reads the fetched mails through the readers of the mailbox (`readers`). On creation `mail` enters one reader and names it to the drone.
- With `mail:importer` the drone account reads all mailboxes in the room of the `mail` module.

**From kernel 0.12 on (planned):**

- You assign `connector` at a room, and likewise the read profile of `mail`.
- The mailbox at `mail` lives under the room of the connection. `readers` stays empty. The rights of the room apply.

### Who calls which operation

| Operation | Caller | Effect |
|---|---|---|
| `connect {room, address, importSince, label?}` | Whoever may create connections in the room | Creates the connection in the room and starts a sign-in. At most 5 sign-ins per person and hour. |
| `signIn {id}` | Whoever may write the connection | Starts a new sign-in for an existing connection. |
| `cancelSignIn {id}` | The person who started the sign-in | Cancels the sign-in. |
| `disconnect {id}` | Anyone who may write the connection or who created it | The drone deletes the token. The connection becomes `getrennt`. |
| `remove {id}` | Anyone who may write the connection or who created it, or the administrators | The drone deletes the token. After that the module deletes the connection. The administrators may do this in every state. |
| `forceRemove {id}` | Only the administrators | Deletes a connection that has been in `trennen` or `entfernen` for at least 7 days. For the case that the drone no longer answers. |
| `setDrone {account}` | Only the administrators | Names the drone account. |

All these operations are only for person accounts, not for drone or agent accounts. Other accounts receive `pz.person_required`.

The drone reports through operations of its own: `signInStart`, `signInCode`, `signInDone`, `signInFailed`, `connectionState`, `forgotten`, `mailboxCreated` and `importState`. Only the named drone account may call them.

After `forceRemove` the token can still be in the store of the drone. The drone removes the entry during reconciliation, at the earliest 24 hours after it first noticed that the connection is missing. In this case have the access revoked at Microsoft. The same holds after every `remove`: the connection is deleted afterwards, and i3cm no longer reminds of the revocation.

### A mailbox at most once per tenant

The address of a connection is unique in the tenant and cannot be changed.

- A second `connect` with the same address ends with `pz.mailbox_connected`, no matter in which room. The message names neither the room nor the ID of the other connection.
- This holds in every state of the connection until it is removed.
- **Exception:** a connection that was never connected and whose sign-in has ended does not hold the address. The next `connect` with the same address deletes it in the same order, no matter who calls it. This way a mistyped or foreign address does not stay occupied.
- `connect` thereby reveals whether an address is connected in the tenant. This is accepted.
- A connection stays with the Microsoft account of its first sign-in. If a later sign-in reports another directory or another account under the same address, the module refuses with `pz.other_account`.
- Whoever wants to share a mailbox with others gives them rights to the room.

### The mailbox at `mail`

- After the first successful sign-in the drone calls the operation `createConnectionMailbox` at `mail`. `mail` creates a mailbox (`mail:Mailbox`) for the connection.
- The drone remembers the ID in its store and reports it with `mailboxCreated`. After that it is in the field `mailbox` of the connection.
- The ID is set once. The module later refuses another ID with `pz.mailbox_differs`.
- The drone fetches only into this mailbox and deposits drafts only there.
- If `mail` already has an orphaned mailbox of the same address, for example after an earlier connection was removed, `mail` adopts it for the new connection. The mails fetched earlier then stay in the same mailbox.
- If the creation fails, the drone retries hourly. Until then it fetches nothing, and deposits fail.

### What the module checks itself

- **Timeout.** Every 5 minutes the module ends sign-ins whose code expired more than 5 minutes ago. Likewise sign-ins that wait longer than 30 minutes without a code.
- **Cleanup.** Every hour the module deletes sign-ins that have ended, 30 days after they were asked for. Connections stay.

There is no account check any more. **When a person leaves, nothing happens by itself:**

- The connections they created stay connected. They belong to the room.
- Withdraw the person's rights to the room and deactivate their account.
- If the mailbox is to be no longer connected either, remove the connection with `remove` and have the access revoked at Microsoft.

### Messages during setup and administration

| Code | Meaning | What to do |
|---|---|---|
| `pz.admin_required` | `setDrone` without the administration right. | Call as an administrator. |
| `pz.not_a_drone` | The account named in `setDrone` is not a drone account. | Give the ID of a drone account. |
| `pz.no_drone` | No drone named. | Call `setDrone`. |
| `pz.not_the_drone` | An account other than the named drone account reports. | Check `setDrone` and the token of the drone. |
| `pz.not_set_up` | The settings or the room of the module are missing. | Deactivate and reactivate the module, or ask the operator. |
| `pz.not_allowed` | `connect` without the right to create connections in the room. | Assign `connector`. |
| `pz.mailbox_connected` | The address is already connected in the tenant. | Grant rights to the room of the existing connection, or remove it. |
| `pz.not_stuck` | `forceRemove` before the 7 days have passed or in the wrong status. | Use `remove`. The drone confirms within minutes. |
| `pz.not_found` | The object does not exist, or the caller may not operate it. Both cases deliberately have the same answer. | Check ID and rights. |
| `pz.person_required` | The caller is not a person account, or the account is deactivated. | Call as a person. |
| `pz.broken_space` | A person's own room in the module is missing. | Check whether objects of the module were moved. Otherwise ask the operator. |
| `pz.bad_params` | A parameter is missing or wrong. | Check the call. |
| `pz.bad_address` | The address does not follow the supported pattern. | See [Unsupported addresses](#unsupported-addresses). |
| `pz.write_via_operations` | Someone tried to write an object of the module directly. | Use the operations. |

## What administrators see and what they do not

**You see** (profile `admin`):

- all connections in all rooms: address, label, status, timestamps, the Microsoft directory, the identifier and the name of the signed-in Microsoft account, who created it, the ID of the mailbox at `mail`, the fetch state, the last error code;
- all sign-ins with status and result. While a sign-in waits for the code to be entered, also the device code. After the end the module deletes the code;
- the settings.

The view `connections` shows every person the connections they may read. With the profile `admin` you see all connections of the tenant there. With `connector` a person likewise sees all of them before kernel 0.12, and from kernel 0.12 on (planned) the ones in the rooms where they hold the profile.

**Through Postzugang you do not see:**

- tokens, passwords or keys. They are never in the kernel. No path leads them from the drone to the kernel;
- the content of the mailboxes. The fetched mails are at `mail`. The rights there govern who reads them.

**You cannot:**

- cancel the sign-in of another person (`cancelSignIn`). But you can remove the connection (`remove`);
- disconnect a connection that you did not create (`disconnect`) without the write right, or sign any connection in again (`signIn`) without it.

The limits of these assurances are in the next section.

## Residual risks

This section names what Postzugang does not protect against. Read it before you introduce Postzugang.

### Accepted: device code phishing

Whoever may create connections can get any user of Microsoft 365 to pull their own mailbox into the attacker's room. The attacker calls `connect` with the foreign address and passes the code on, for example on the phone. If the victim enters the code at Microsoft and consents, the mailbox is connected. The victim need not have an i3cm account and need not belong to your organisation.

- The notice mail makes this visible to the victim. It names the tenant, the room and the requesting person. It does not prevent it.
- A mail program can show a login or name that looks like a domain as a link in the notice mail.
- Give `connector` only to people whom you trust with this. Instruct all people: never enter a code at Microsoft that you did not request yourself.

### Accepted: rights to the room

Whoever has rights to the room reads the mails of every mailbox connected there. Whoever may write the connection can disconnect it, remove it and sign it in again; whoever created it can disconnect and remove it. Whoever may confirm in `mail` has drafts deposited in the mailbox.

- The drone cannot check room rights and does not try. It relies on the kernel and on `mail`.
- Before kernel 0.12, `connector` holds in the whole tenant (see [Transition](#transition-before-and-from-kernel-012)).
- Whoever can change the rights of a room thereby widens the circle of readers of all mailboxes connected there. The owner of the mailbox learns nothing of it.

### The tenant administrators are trusted

Whoever administers the tenant can bypass the safeguards of the module. Postzugang assumes that these people are trustworthy.

- **Granting rights.** The administrators can give themselves rights to every room and then read the mails of the mailboxes connected there.
- **Token for the carrier of the module.** The administrators can issue a token for the carrier account `postzugang:system`. The hook recognises only the identity, not the path. With such a token the objects of the module can be written directly, past all hooks.
- **`move` bypasses the hooks.** Moving an object into another room triggers no hook. Whoever may move a connection thereby changes who sees and operates it. The notice mail keeps naming the room at the time of the sign-in. Do not move objects of the module.
- **View of device codes.** The administrators read the code of a running sign-in. With another Microsoft account it is of no use: the drone demands the account of the address.
- **Installed modules.** Hooks of other modules run in orders of the carrier with its rights. Installed modules count as trusted.

### The drone account

Whoever holds the token of the named drone account can send reports to the module. They can show a person the code of a sign-in flow of their own. Microsoft names "DavMail" then, too; the person does not recognise the difference by the name of the application. In this case, however, the notice mail is missing in the mailbox, or the connection in i3cm does not become "Connected". With the token of the drone account the following is also possible:

- **Reading and delivering mails.** With `mail:importer` the account reads the mailboxes at `mail` and can deliver messages into them. Before kernel 0.12 this holds for all mailboxes in the room of the `mail` module.
- **Reading pending deposits.** The drone collects every deposit order including the message from the `mail` module. Whoever has the token can do the same.
- **Reporting results of deposits.** They can report deposits as done or failed without anything having been deposited.
- **Forging reports of the drone.** They can report connections as disconnected, expired or connected and set the fetch state. The module trusts the named account. They do not obtain a token for a mailbox this way.

This gives them no access to the mailboxes at Microsoft: the tokens are at the drone, not in the kernel.

Treat the token of the drone account like the password of all connected mailboxes. Give it only to the operator. Replace it on suspicion.

### Account administrators at Microsoft

Whoever administers accounts in a Microsoft directory stands outside i3cm. Such people can reset passwords, give themselves access to mailboxes and revoke sign-ins. They can sign in as a person and redeem a code. Postzugang does not protect against this and does not notice it. If the Microsoft administration changes the sign-in name of a mailbox, the connection no longer fits: the address of a connection cannot be changed. Remove the connection and connect again.

### The access is broader than the use

The token allows reading and writing all mails of the mailbox. Of this the drone uses reading when fetching, depositing drafts, finding the drafts folder and the notice mail. Whoever takes over the drone, its secret and its store at the same time has the full access of the token to all connected mailboxes. Sending is not part of the requested scope.

### Disconnecting does not revoke at Microsoft

Disconnecting and removing delete the token only at the drone. The consent at Microsoft remains until someone removes it there with the account of the mailbox. Point this out to people (see [user guide](../user/README.md)).

### Fetched mails stay

Disconnecting and removing delete no mail at `mail`. Whoever has rights to the room keeps reading the fetched mails. If the same address is connected again later, `mail` adopts the orphaned mailbox for the new connection. The mails fetched earlier are then visible to the readers of the new connection. Delete the mailbox at `mail` if this is not wanted.

### Fetched mails cannot be deleted

`mail` freezes every incoming mail on import. A misdirected mail or spam in the inbox that Microsoft did not file as junk stays in `mail` for good; the drone never fetches junk or trash. *Open question:* how unwanted mail is taken out of access and search without deleting it is not decided yet.

### Failed drone

If the drone fails without ending cleanly, DavMail keeps running in the tool `work`. The tokens of all injected connections then stay in memory and on the tmpfs of the tool, for at most 24 hours. Whether DavMail reliably ends after this period is not proven. During this time no disconnecting and no removing takes effect. When the drone starts again, it retrieves the tokens and stops the tool.

### What the drone trusts the kernel for

The drone checks every deposit itself, but with data from the kernel.

- **The kernel decides who may confirm.** Status, sign-in counter and address of the connection come from the kernel. Likewise who confirmed a deposit and when. The drone only demands that a confirmation is there and fresh.
- **The drone itself holds the binding to the mailbox.** The ID of the mailbox at `mail` is in its store. An order for another mailbox fails, even if the kernel issues it for this connection.
- **Whoever takes over the kernel,** or reads and alters the path between drone and kernel, can have arbitrary messages deposited as drafts in every connected mailbox. They also read all fetched mails, because the drone delivers them to the kernel.
- **They can have all tokens deleted.** If the kernel reports connections as disconnected or newly signed in, the drone discards the entries. The people then sign in again.
- Tokens, encrypted tokens and passwords never go to the kernel.

### Unsupported addresses

The drone uses addresses only if they follow a fixed pattern:

- before the `@`: lower-case letters `a–z`, digits, `.`, `_`, `+`, `-`;
- after the `@`: lower-case letters `a–z`, digits, `.`, `-`, with at least one dot.

Not supported are therefore:

- sign-in names with an apostrophe (such as `o'neil@…`);
- guest accounts with `#EXT#` in the sign-in name;
- umlauts and other characters outside ASCII.

`connect` refuses such addresses with `pz.bad_address`. Upper-case letters do no harm: the module writes the address in lower case. The module additionally allows `%` before the `@`, the drone does not. Such a sign-in ends at the drone with `pz.bad_address`.

### Further limits

- **Several directories are untested.** If there are connections from two Microsoft directories, DavMail renews the tokens through a common endpoint of Microsoft. Whether this holds has not yet been proven with real accounts from two directories.
- **`importSince` and the address are fixed.** There is no operation to change either. Whoever wants to fetch more removes the connection and connects again.
- **Sign-ins run one after another.** A sign-in occupies the tool `signin` until it ends. The order of those waiting is not guaranteed.
- **A sign-in interrupts fetching and deposits.** Every successful sign-in briefly restarts the tool `work`. Deposits wait during this time and are retried.
- **No deposit and no fetching during a sign-in.** While a connection is being signed in again, it is not `verbunden`. Its deposits then fail for good.
- **Renewed tokens can get lost.** If the tool `work` crashes before the drone has retrieved a renewed token, the connection can become `abgelaufen`. The same can happen on disconnecting: if the drone cannot retrieve the tokens three times, it stops the tool anyway, so that the token of the disconnected connection is deleted. The person then signs in again.
