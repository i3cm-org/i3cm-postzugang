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

- **Kernel 0.13.0-beta.5 or later.**
- **Module `tasks` 0.7 or later.** An expired sign-in becomes a task at the connection.
- **Modules `mail` 0.16 or later and `dms` 0.6 or later.** The module `postzugang` requires `base`, `dms`, `mail` and `tasks`. With an older `mail` use `postzugang` 0.6. `mail` also runs without `postzugang`.
- **Way module `mail-imap-proposal`,** if drafts are to be deposited. It brings the profile and the lists for the drone that deposits, and comes from this repository (`ways/mail-imap-proposal`). Without it the operator switches deposits off (`PZ_DEPOSIT=off`).
- **Accounts of organisations.** Every mailbox belongs to a Microsoft 365 account of an organisation. Any directory works; renewing tokens of accounts from two directories in the same tool is not yet proven. The drone refuses personal Microsoft accounts.
- **Supported addresses.** See [Unsupported addresses](#unsupported-addresses).
- **Consent at Microsoft.** People consent to the application DavMail during the sign-in. Depending on the settings of the respective Microsoft directory, its administration has to allow this consent.
- **Device code flow allowed.** Microsoft recommends blocking the device code flow with Conditional Access, and many directories do. Where it is blocked, no sign-in works until the directory's administration makes an exception.
- **One drone.** The operator provides one drone with its two tools for the tenant (see [operator guide](../operator/README.md)).

## Setup

1. **Activate the modules.** Activate `mail`, then `mail-imap-proposal`, then `postzugang`. On activation the module creates its settings object (`postzugang:Config`).
2. **Create the drone account.** Create a drone account. Assign it three profiles, each **without a room**:
   - `postzugang:signer`;
   - `mail:fetcher` for fetching the mails;
   - `mail-imap-proposal:depositor` for depositing drafts (not needed with `PZ_DEPOSIT=off`).

   The drone checks at start and every minute whether its account holds these profiles. If one is missing, it does no work and names it in its log. Only profiles assigned to the account itself count, not those of a group. Assigned at a single room instead, a profile passes this check but the drone finds nothing.

   Give the token of the account only to the operator of the drone.
3. **Name the drone.** As an administrator, call the operation `setDrone` with the ID of the drone account: `setDrone {"account": "<ID>"}`. Only reports of this one account count. A second account with `signer` reports nothing.
4. **Authorise people.** Every person who is to connect mailboxes needs, **at the room** in which the mailbox is to live:
   - `postzugang:connector`: create, read and operate connections in this room and below;
   - `mail:reader`: read the fetched mails (see the documentation of the `mail` module).

   Assigned without a room, `connector` gives nothing. Do not assign `postzugang:owner`: the module does that itself.
5. **Choose the room.** Decide which mailbox lives in which room. The room must hang in the room tree (with a parent room). Rooms that a module brings along and the own room of another person are refused (`pz.bad_room`). Whoever has rights to the room reads the mails of every mailbox connected there.

Without a named drone, `connect` and `signIn` refuse with `pz.no_drone`.

### The settings (`postzugang:Config`)

There is exactly one settings object per tenant.

| Field | Meaning | Who sets it |
|---|---|---|
| `drone` | The drone account whose reports count. | The administrators with `setDrone`. |
| `msTenant` | No meaning. The field stays readable, but is no longer set and no longer checked. | Nobody. |

Nobody writes the object directly. You can repeat `setDrone`, for example after replacing the drone account. From kernel 0.13.0-beta.1 the named drone account cannot be deleted (`object.referenced`): name another one with `setDrone` first, or deactivate the account. Frozen settings do not protect it.

### Pausing the drone

From kernel 0.13 the configuration of the drone account (`base:DroneConfig`) has the switch `paused`. With `paused: true` the drone fetches no mails and deposits no drafts. It asks for the switch about once a minute and finishes the cycle it is in; while the kernel does not answer, it takes longer. Sign-ins, new mailboxes and the dropping of tokens after a disconnect go on. With `paused: false` it goes on where it stopped. A confirmation of a draft is valid for 7 days, also during a pause; after that the draft has to be confirmed again.

A pause is no lock-out: the account keeps its rights and its token. To shut the drone out, deactivate its account.

### Upgrading to version 0.14.1 and the drone to 0.8.1

Update the drone first, then the module. The module now has `mail` create the mailbox of a connection. The profile `postzugang:signer` therefore loses the right to create mailboxes and inbound channels in every room, and the right to read rooms. Nobody has to assign anything. With an older drone a new connection gets no mailbox under this version of the module, and the log of the drone names `rights.denied`; after the update of the drone the mailbox comes by itself. Connections that have a mailbox go on as before.

### Upgrading to version 0.14.0 and the drone to 0.8.0

Update the drone first, then the module. New is **Pause fetching** on a connection: the drone fetches no more mails from this mailbox, and the sign-in stays. An older drone does not know the pause and would go on fetching although the connection shows it as paused. Before you ever go back to an older module, resume all connections: it has no operation for that. Connections that exist go on as before; nobody has to do anything.

What an update passed over because a room was closed, the module now does by itself within an hour after the room is opened.

### Upgrading the drone to version 0.7.3

Up to 0.7.2 a deposit whose report was refused, for example because the room of the mailbox was closed in that moment, could hold up all other deposits of the tenant. Now it rests, and the others go on. Module and way module stay as they are.

### Upgrading the drone to version 0.7.2

With a closed room (kernel 0.13.0-beta.6 or later) the drone no longer counts a refused mail against that mail. It rests for 60 minutes and then goes on where it stopped. Drone and module can be updated in either order.

### Upgrading the drone to version 0.7.0

The drone now tells `mail` that a mail came by IMAP, and in which further folder it found a mail that is there already. Mails fetched before keep the origin `import`. When the drone looks at such a mail again, for example after its progress got lost, `mail` notes the origin `imap` at it, once per folder. Update `mail` to 0.22.5 first; with an older one the drone works as well, but the same place can be noted twice. Nothing else is to be done.

### Upgrading the drone to version 0.6.0

Update `mail` to 0.22.4 or later first, then the drone. With an older `mail` this drone deposits no drafts: each deposit is tried again and fails after several attempts. Fetching and sign-ins do not depend on it. The module `postzugang` and the way module stay as they are.

Up to 0.5.1 a draft could be deposited twice: when the drone's report got lost and the person had already sent or moved the draft, the drone wrote it again. Now it is not written a second time. When it stays open whether a draft was deposited, the deposit ends as unclear, and the person looks into the mailbox. One case remains: a draft deposited by the old drone whose report was still missing at the moment of the update. Let the drone work off the queued deposits before you update.

### Upgrading to version 0.13.0

It needs kernel 0.13.0-beta.5 or later; an older one refuses the module. Update the kernel first, then the module. Only from this kernel on nobody can delete a connection past the module by way of a foreign part.

From kernel 0.13.0-beta.6 on a room can be closed (protected against writing). Up to 0.12.3 one closed room with an open sign-in kept all other sign-ins of the tenant from expiring, and the check for a standstill of fetching could fail for all mailboxes. Version 0.13.0 leaves closed rooms out; see [Closed rooms](#closed-rooms). Stored data does not change.

### Upgrading to version 0.12.3

From `tasks` 0.9 an expired connection also lies in the task tray of the person who has to sign in again. When that person signs in, the notice mail of versions up to 0.12.2 may name the tray instead of the connection's room. Version 0.12.3 names the connection's room. With `tasks` 0.9 the assigned person, and the deputy named for an absence, see this task in the tray, with the mailbox address in its subject; the tray does not show them the connection or its mails. This version changes no rights and no stored data; the drone stays at 0.5.1.

### Upgrading to version 0.12.2

From kernel 0.13.0-beta.5 a room keeps its name in another place. Versions up to 0.12.1 do not find it there: the notice mail in a newly connected mailbox says "Raum: (unbekannt)" instead of the room, and the form for connecting a mailbox lists rooms by their ids. Rights, fetching and stored data are not affected. Version 0.12.2 finds the name on every kernel from 0.13.0-beta.3. Coming from 0.12.1, kernel and module can be updated in either order. The drone stays at 0.5.1.

### Upgrading to version 0.12.1

It needs kernel 0.13.0-beta.3 or later; an older one refuses the module. Update the kernel first, then the module. The drone stays at 0.5.1. The operations and the types are those of 0.12.0.

A task that concerns a connection or a sign-in no longer keeps `remove` and `forceRemove` from deleting it, nor does a document of `dms`: with the `tasks` that kernel 0.13.0-beta.3 brings (0.8.0-alpha.8) and with `dms` 0.7.0-alpha.20 or later, such a link ends when the connection is deleted, and the task or the document stays.

Each section of the upgrade now ends after about three seconds. Up to 0.12.0 it could run into the kernel's time limit on a busy host with many expired connections; the module then stayed blocked (`module.upgrade_pending`, in the log `module.timeout`). If that has happened, install 0.12.1.

### Upgrading to version 0.12.0

**Coming from a version before 0.11.0**, the order depends on the kernel you have. The image of kernel 0.13.0 brings `tasks` 0.8 with it.

- **From version 0.3.1 or earlier, as on a stable kernel 0.12** (which refuses every later version): update the kernel first, then install `dms`, `tpl`, `mail` and this module in this order, each in its newest version and by its own guide. Versions up to 0.3.1 put no tasks on connections, so the update of `tasks` has nothing to trip over. Until this module is updated, an expired sign-in is not reported by a task.
- **From a pre-release of kernel 0.13 with version 0.4.0 to 0.10.0:** install 0.11.0 first, then update the kernel, then install 0.12.0 or later. With an older version on the new kernel the update of `tasks` can fail (see version 0.11.0 below). If that has happened, install the newest version; the next module sync brings the update of `tasks` to its end.

What changed in 0.12.0:

- `remove` and `forceRemove` refuse a connection that other objects still point at with a reference that protects it, or at one of its sign-ins (`pz.referenced`), before the drone drops the token. The message names the type and the field where the module can read them (`fields`), or only that there are such objects (`moreHidden`); `GET /v1/objects/{id}/blockers` lists them for a tenant administrator. Take the connection out there first. If something points at the connection only after `remove`, the drone drops the token, the connection stays as `getrennt` in the failure list, and a retry deletes it once nothing points at it. `disconnect` works meanwhile.
- An ended sign-in that something points at is not deleted after 30 days, but stays until nothing does.
- Connections, sign-ins, rooms and settings of the module cannot be cloned (`object.no_clone`).

### Upgrading to version 0.11.0

**Update this module before `tasks` 0.8, or together with it.** With an older version `tasks` 0.8 cannot mark the tasks on connections as open: if there is one, the update of `tasks` fails, and `tasks`, `dms` and `mail` stay locked with `module.upgrade_pending`; without one, an expired sign-in can no longer be reported. If that has happened, install this version; the next module sync brings the update of `tasks` to its end.

Update the module and the drone (0.5.1), in any order. Both now pass by objects that were frozen before 0.9.0 or by a redaction:

- A frozen open sign-in no longer keeps the drone from starting other sign-ins. After 30 minutes its connection leaves the state "signing in" and can be signed in, disconnected or removed.
- A frozen connection can still not be signed in, disconnected or removed with `remove`. An administrator now deletes it with `forceRemove`, without the wait of 7 days; its address is free again. The drone drops the token at the earliest 24 hours after it noticed that the connection is missing, so have the access revoked at Microsoft. If the connection was frozen while it was being disconnected or removed, the drone drops the token at once but cannot report it: the connection then lands in the failure list until `forceRemove`.
- With frozen settings the drone goes on, but a standstill is not reported, and `setDrone` cannot name another drone.

### Upgrading to version 0.10.0

It needs kernel 0.13.0-alpha.2 or later; the drone stays at 0.5.0. Update the kernel first: an older one refuses the module, because there the address of a removed connection would stay taken. A removed connection now keeps its address in the deleted object and in the history; before, the address was overwritten in the deleted object and stayed only in the history. The mailbox can be connected again as before.

### Upgrading to version 0.9.0

Update the module; the drone stays at 0.5.0. From now on the kernel refuses to freeze a connection, a sign-in, the own room of a person (`postzugang:Space`) or the settings (`object.no_freeze`). What is frozen already stays frozen, and freezing cannot be undone: a frozen connection can no longer be signed in, disconnected or removed, the drone keeps its token, and its address stays taken; with frozen settings a standstill may not be reported. An open sign-in that was frozen no longer keeps the others from expiring, but it stays open, its connection stays in the state "signing in", and it can keep the drone from starting other sign-ins. The operator can still freeze such an object by a redaction, but only with `--freeze-structure`.

### Upgrading to version 0.8.0

Update the module; the drone stays at 0.5.0. Connections, sign-ins and the own rooms of persons name their person only by the account id from now on. The update converts the stock, except frozen objects. This prepares for a coming kernel version in which a reference keeps its target from being deleted: the account of a person can still be deleted there. A task "sign in again" or "revoke the access" that is assigned to the person still names the account; deactivate the account first, then the hourly check hands the task to `processOwner`, at most 20 tasks per run. Reassign by hand: a task that belongs to a task tree or a series, one that was given further assignees by hand, and a closed task "revoke the access".

The update writes every connection once, except frozen ones. If it stops with `lock.held` or `order.retry`, because something else was writing a connection or the account of a person at that moment, the module stays locked with `module.upgrade_pending`; the operator repeats the module sync, and nothing is lost or done twice. A module that an earlier update (0.4.0 to 0.7.0) left in that state because of a frozen connection gets through with this version.

Do not freeze connections, sign-ins, the own rooms of persons or the settings of this module; from 0.9.0 on the kernel refuses it.

A connection stays when the account of its person is deleted: it goes on fetching, and when it needs a new sign-in, the task goes to `processOwner`.

### Upgrading to version 0.7.0

It brings the right on channels (`dms:Channel`) that `mail` asks of the drone from 0.15 on. Update `dms` and `mail` first, then this module: the kernel refuses it while `dms` does not know the type. Between the two updates new connections get no mailbox; the drone tries again by itself. Mailboxes that exist go on. The drone stays at 0.5.0.

### Upgrading to version 0.6.0

Update the module and the drone (0.5.0) together. An older drone does not give the sign of life: after six hours it would be in the failure list as silent. The watch starts with the update.

### Upgrading to version 0.5.0

Update the module and the drone (0.4.0) together: stop the drone, update the module, start the new drone. An older drone does not find the tokens to delete, and a newer one needs this version of the module. Connections that were being disconnected or removed go on by themselves. If the drone is updated late, the people concerned get the task to revoke the access after a day.

### Upgrading to version 0.4.0

1. Upgrade the kernel to 0.13.0-alpha.2 or later and `tasks` to 0.7 first. An older kernel refuses the module. It does not check the version of `tasks`: with an older one the drone cannot report an expired sign-in, and the update fails if a connection has already expired.
2. Update the module. Connections that have already expired get their task during the update.
3. Assign `processOwner` to whoever is to look after connections without an active person. Without a holder nobody sees these tasks through this role.

The drone stays as it is.

### Upgrading to version 0.3.0

Profiles no longer carry conditions. Rights act at the room of the assignment. Do these steps together with the operator, in this order. If the kernel is upgraded from a version before 0.12 at the same time, it does not load the old version of the module (`module.conditions_unsupported`); nothing is lost, and the module works again after step 3. Install `mail` 0.14 before the two modules of this repository, otherwise the kernel refuses them (`profile.unknown_type`).

1. Stop the drone.
2. Activate `mail-imap-proposal`, unless drafts are not to be deposited.
3. Update the module. It works through the stock in sections and assigns `owner` to every person who already has an own room in the module. Connections, mailboxes and tokens stay as they are; nobody signs in again.
4. Assign the drone account `mail:fetcher` and `mail-imap-proposal:depositor` without a room, and end its assignments of `mail:importer` and `mail:depositor`.
5. Assign `connector` at a room to everyone who has held it without one. **Until then these people can neither connect mailboxes nor sign in again.**
6. End assignments of `postzugang:owner` made by hand without a room. They no longer give anything.
7. Have the operator start the drone in version 0.3.0 or later. Drone 0.1.0 does not work with this version.

From version 0.1.0 of the module the following holds as well:

- Connections stay in the person's own room. The person keeps reading them there.
- `importSince` becomes the time of the update. So the drone fetches only mails from the update on.

## Rights and profiles

| Profile | For whom | What it allows |
|---|---|---|
| `postzugang:connector` | People, at a room | `create`, `read` and `write` on connections, `read` on rooms, at the room of the assignment and below. Whoever has it creates connections there, reads them and operates them through the operations. Whoever created a connection may disconnect and remove it, even without this profile. |
| `postzugang:owner` | People, assigned by the module | Reads what lives in the person's own room in the module: their sign-ins and connections from version 0.1.0. The module assigns it at this room with the first `connect` or `signIn`. |
| `postzugang:admin` | Administrators | Reads all connections in all rooms, all sign-ins and the settings. May call `setDrone`, `remove` and `forceRemove`. Sees in the failure list tokens the drone could not delete and mailboxes that are no longer fetched, and may retry them. Whoever administers the tenant (`base:admin`) counts as well. |
| `postzugang:processOwner` | People who look after connections whose person has no active account any more | Reads all connections and **all tasks of the tenant, also those of other modules and those people made for themselves**. Assign it sparingly. The task "sign in again" of such a connection goes to this role. The holder sees what is open; signing in again also needs `connector` at the room, and the password of the mailbox. |
| `postzugang:signer` | The drone account, without a room | Reads all connections, sign-ins and settings. Reports through operations. On tokens to delete it may also write, to lock them and to report failed attempts. Reads no rooms and no accounts, and creates nothing. |
| `postzugang:keeper` | The carrier of the module (`postzugang:system`) | Writes all objects of the module, connections in every room. No human and no drone receives this profile. |
| `postzugang:granter` | The carrier `postzugang:assigner` | Assigns `owner` to a person at that person's own room, nothing else. No human and no drone receives this profile. |

Principles:

- **Writing happens only through operations.** A hook refuses every direct create, change, delete, link and unlink on the objects of the module. This holds for every identity except the carrier, including the administrators and people with `connector`. The code is `pz.write_via_operations`. The exception is the task on a connection: whoever may write tasks there edits its status, notes, dates and assignees. Do not hang subtasks under it: one without a room of its own blocks signing in again, disconnecting and removing until it is deleted.
- **The right to the room decides.** `connect` asks the kernel whether the calling person may create connections in the named room (`create`). `signIn`, `disconnect` and `remove` ask whether they may write the connection (`write`). In addition, `disconnect` and `remove` are always open to the person who created the connection. The write right only marks who may operate. The hook still does not allow direct writing.
- **Sign-ins stay private.** The sign-in with the device code lives in the own room of the person who started it. `connect` and `signIn` create this room on the first call and give the person `owner` there. Other readers of the room of the connection do not see the code.
- **The field `ownerId` of the connection** names who created it. No rights follow from it.
- **The profile `admin` carries a write right on the settings.** It only marks who administers.

### Rights per room

- You assign `connector` and `mail:reader` at a room. They act there and in the rooms below.
- The mailbox at `mail` lives under the room of the connection. The rights of the room apply.
- Assigned at the topmost room by its id, `connector` holds in the whole tenant. Do this only for people whom you trust with all connected mailboxes.

### Who calls which operation

| Operation | Caller | Effect |
|---|---|---|
| `connect {room, address, importSince, label?}` | Whoever may create connections in the room | Creates the connection in the room and starts a sign-in. At most 5 sign-ins per person and hour. |
| `signIn {id}` | Whoever may write the connection | Starts a new sign-in for an existing connection. |
| `cancelSignIn {id}` | The person who started the sign-in | Cancels the sign-in. |
| `pauseFetching {id}` | Anyone who may write the connection or who created it, or the administrators | The drone fetches no more mails from this mailbox. The sign-in and deposits stay. |
| `resumeFetching {id}` | Anyone who may write the connection | The drone goes on where it stopped, without a new sign-in. |
| `disconnect {id}` | Anyone who may write the connection or who created it | The connection becomes `getrennt` at once. The drone deletes the token. |
| `remove {id}` | Anyone who may write the connection or who created it, or the administrators | The drone deletes the token. After that the module deletes the connection. The administrators may do this in every state. |
| `forceRemove {id}` | Only the administrators | Deletes a connection whose token the drone has not deleted for at least 7 days, for the case that the drone no longer answers; or a frozen connection, at once. |
| `setDrone {account}` | Only the administrators | Names the drone account. |

All these operations are only for person accounts, not for drone or agent accounts. Other accounts receive `pz.person_required`.

The drone reports through operations of its own: `signInStart`, `signInCode`, `signInDone`, `signInFailed`, `connectionState`, `forgotten`, `makeMailbox`, `mailboxCreated`, `importState` and `alive`. Only the named drone account may call them.

**When the drone cannot delete a token,** it tries for about 14 hours. Then the connection is in the failure list under "forget", with the step that failed. Have the operator repair the drone, then choose "retry". "Discard" is refused (`pz.token_not_dropped`), because the token would stay in the drone unnoticed. The profile `postzugang:admin` sees the list and may retry. Independently of that, the person who connected the mailbox gets the task to revoke the access at Microsoft after 24 hours.

**When fetching stands still** for six hours, it is in the failure list under "fetch". One entry on the settings of the module means that the drone as a whole is silent: have the operator look at it. An entry on a connection means that only this mailbox is not fetched; the log names the error. After the repair choose "retry"; the entry does not go by itself. If fetching still stands, it is back within half an hour. "Discard" is refused (`pz.still_watched`). For a mailbox nobody needs any more, disconnect it, then "retry" clears the entry. A paused drone is not reported as long as it runs; one that is switched off is. A connection whose fetching is paused is not reported.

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

- After the first successful sign-in the drone asks the module for a mailbox, and the module calls the operation `createConnectionMailbox` at `mail`. `mail` creates a mailbox (`mail:Mailbox`) for the connection.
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

### Closed rooms

From kernel 0.13.0-beta.6 on a room can be closed: nobody writes in it, not even the module. For a connection in a closed room this means:

- **Pause the fetching first** on the connections in the room (`pauseFetching`) and resume it after the opening (`resumeFetching`). Then the drone fetches nothing there, no entry appears in the failure list, and after resuming it goes on within a minute or two. Only someone with the right to write the connection (`connector` at the room) can resume; an administrator without it can only pause. What follows about fetching holds for connections that are not paused.
- **Nothing new.** No mailbox is connected there, nobody signs in again, and the drone fetches no mails. No mail is lost: after the room is opened the drone goes on where it stopped, at the latest after 60 minutes.
- **A deposit** already queued waits until the room is open. If the draft was written just before, it lies in the mailbox once, and `mail` learns of it at the latest 60 minutes after the opening.
- **An open sign-in** stays as it is and ends after the room is opened.
- **`disconnect` and `remove` are refused** with `room.protected` or `pz.not_allowed`, and the drone keeps the token. Disconnect mailboxes nobody needs before you close the room. To end the access without opening the room, revoke it at Microsoft.
- **Exception with kernel 0.13.0-beta.6 only: a connection with an open task.** It also lies in the task tray of the person who has to sign in again. That tray is not closed, so the module can still write the connection, and the person who connected the mailbox can disconnect and remove it. Do not rely on this: from kernel 0.13.0-beta.7 on such a connection is closed like any other.
- **After opening** the failure list may show once that no mail was fetched for six hours, if the room was closed longer than that. Choose "retry"; when fetching has resumed, the entry stays away.
- **Do not close the room `postzugang` of the module** or one above it. Then nobody can sign in, open sign-ins do not expire, and a drone that has stopped is not reported.

### Messages during setup and administration

| Code | Meaning | What to do |
|---|---|---|
| `pz.admin_required` | `setDrone` without the administration right. | Call as an administrator. |
| `pz.not_a_drone` | The account named in `setDrone` is not a drone account. | Give the ID of a drone account. |
| `pz.no_drone` | No drone named. | Call `setDrone`. |
| `pz.not_the_drone` | An account other than the named drone account reports. | Check `setDrone` and the token of the drone. |
| `pz.not_set_up` | The settings or the room of the module are missing. | Deactivate and reactivate the module, or ask the operator. |
| `pz.not_allowed` | `connect`, `signIn`, `disconnect` or `remove` without the right to create or change connections in the room, or the room is closed. | Assign `connector`, or open the room. |
| `room.protected` | The room of the connection is closed (protected against writing). | Open the room, then try again. |
| `pz.mailbox_connected` | The address is already connected in the tenant. | Grant rights to the room of the existing connection, or remove it. |
| `pz.token_not_dropped` | "Discard" in the failure list for a token that is not deleted. | Repair the drone and retry. After 7 days `forceRemove` is possible. |
| `pz.still_watched` | "Discard" in the failure list for a standstill of fetching. | Repair the cause and retry. Disconnect a mailbox nobody needs. |
| `pz.not_stuck` | `forceRemove` before the 7 days have passed, or no token is waiting to be deleted, and the connection is not frozen. | Use `remove`. The drone confirms within minutes. |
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

The view `connections` shows every person the connections they may read. With the profile `admin` you see all connections of the tenant there. With `connector` a person sees the ones in the rooms where they hold the profile, and below.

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
- Whoever can change the rights of a room thereby widens the circle of readers of all mailboxes connected there. The owner of the mailbox learns nothing of it.

### The tenant administrators are trusted

Whoever administers the tenant can bypass the safeguards of the module. Postzugang assumes that these people are trustworthy.

- **Granting rights.** The administrators can give themselves rights to every room and then read the mails of the mailboxes connected there.
- **Token for the carrier of the module.** Before kernel 0.13.0-beta.6 the administrators can issue a token for the carrier account `postzugang:system`. The hook recognises only the identity, not the path. The carrier `postzugang:assigner` can only hand on what `postzugang:owner` allows, below the room of the module. With such a token the objects of the module can be written directly, past all hooks.
- **`move` bypasses the hooks.** Moving an object into another room triggers no hook. Whoever may move a connection thereby changes who sees and operates it. The notice mail keeps naming the room at the time of the sign-in. Do not move objects of the module.
- **View of device codes.** The administrators read the code of a running sign-in. With another Microsoft account it is of no use: the drone demands the account of the address.
- **Installed modules.** Hooks of other modules run in orders of the carrier with its rights. Installed modules count as trusted.

### The drone account

Whoever holds the token of the named drone account can send reports to the module. They can show a person the code of a sign-in flow of their own. Microsoft names "DavMail" then, too; the person does not recognise the difference by the name of the application. In this case, however, the notice mail is missing in the mailbox, or the connection in i3cm does not become "Connected". With the token of the drone account the following is also possible:

- **Delivering mails.** With `mail:fetcher` the account sees which mailboxes exist at `mail` and can deliver messages into all of them. It cannot read the mails there.
- **Having a mailbox made.** For a connection that is connected they can have `mail` create its mailbox. They cannot create other mailboxes. Up to version 0.14.0 of the module they could create empty mailboxes at `mail` and inbound channels at `dms` in any room.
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
