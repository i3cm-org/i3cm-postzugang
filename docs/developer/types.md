# Types, profiles and rooms

The module `postzugang` declares four types in the namespace `postzugang`. Other module sources
import them as `import { Connection } from "@i3cm/postzugang"`. The notation follows the kernel's
type notation: an attribute with `?` is optional, all others are required.

Status values are stored as German words. The display texts below are the English ones
(`i18n/en.ftl`); `i18n/de.ftl` holds the German ones.

Only the module writes these objects, except the task on a connection. A hook refuses every direct create, update, delete, link and
unlink for every identity except the carrier `postzugang:system` (see
[operations.md](operations.md#hook-checkwrite)).

None of these objects can be frozen: the types carry `@noFreeze`, and the kernel answers `object.no_freeze`.
Objects frozen before 0.9.0 stay frozen; the operations and schedules leave them out or answer `object.frozen`.

## `postzugang:Space`

The own room of one person in the module. It holds the person's sign-ins (and connections created
before connections lived in rooms). `connect` or `signIn` creates it on the person's first call.

| Attribute | Value type | Required | Meaning |
|---|---|---|---|
| `ownerId` | `string`, `@unique`, `@indexed` | no | Account id of the person, a plain string, so that the space does not keep the account from being deleted. A person has at most one space. |
| `owner` | `Ref<PersonAccount, "postzugangSpace", "0..1">` | no | No longer set (before 0.8.0). `setup` turns it into `ownerId`. |
| `room` | `Ref<Room, "roomSpace", "0..1">` | yes | The room the space stands for. The space lies in this room itself. |

Display texts: name "Mail access", description "Room of a person in the mail access module".

## `postzugang:Connection`

A connection to one Microsoft 365 mailbox. It lies in the room given at `connect`. The rights of
that room decide who sees and operates it.

| Attribute | Value type | Required | Meaning |
|---|---|---|---|
| `owner` | `Ref<PersonAccount, "postzugangConnections">` | no | No longer set (before 0.8.0). `setup` removes it. |
| `ownerId` | `string`, `@indexed` | yes | Account id of the person who created the connection, a plain string, readable without the right to read accounts. No rights follow from it. Set at `connect`, never changed; it stays when the account is deleted. |
| `address` | `string`, `@unique`, `@indexed` | yes | Sign-in name of the mailbox, lower case. Unique in the tenant. Never changed. A deleted connection keeps it, and it is free again for a new one; connections deleted before 0.10.0 hold `entfernt:<id>` instead. |
| `status` | `Enum`, `@indexed` | yes | See [Connection status](#connection-status). |
| `statusBefore` | `Enum<"getrennt" \| "verbunden" \| "abgelaufen" \| "fehler">` | no | The status before the running sign-in. A sign-in that does not succeed sets `status` back to it (`getrennt` if missing). |
| `statusAt` | `DateTime` | yes | When `status` last changed. |
| `generation` | `Int` | yes | Number of successful sign-ins. `0` at `connect`, `+1` with every `signInDone`. |
| `msTenant` | `string` | no | Microsoft directory id (GUID, lower case) of the first successful sign-in. |
| `signedInOid` | `string` | no | Object id of the Microsoft account of the first successful sign-in. |
| `signedInAs` | `string` | no | Account name of the last successful sign-in; always equal to `address`. |
| `lastError` | `string` | no | Last error of a sign-in or of the token, as compact JSON `{"class":"…","code":"…"}`. Cleared by `signInDone`. |
| `connectedAt` | `DateTime` | no | Time of the last successful sign-in. |
| `checkedAt` | `DateTime` | no | Set by `signInDone`, and by `connectionState` without `status`. |
| `revokeHint` | `boolean` | no | `false` after `signInDone` and while the drone still has to drop the token of a `getrennt` connection (the page then says so). `true` once it has: the view reminds to revoke the app at Microsoft. |
| `label` | `string` | no | Display name, at most 200 characters, control characters removed. |
| `mailbox` | `string` | no | Id of the `mail:Mailbox` the drone fetches into and deposits into. A plain string: `mail` does not depend on this module. Set once by `mailboxCreated`. |
| `importSince` | `DateTime` | no | Mails from this time on are fetched. Only the date counts for the search in the mailbox. Set at `connect`, never changed. |
| `importState` | `Enum<"aus" \| "läuft" \| "fertig" \| "fehler">` | no | State of fetching, see [Fetch state](#fetch-state). |
| `importAt` | `DateTime` | no | When the drone last reported `importState`, or fetching was paused. |
| `importError` | `string` | no | Error of fetching as compact JSON `{"class":"import","code":"…"}`, only while `importState` is `fehler`. Separate from `lastError`. |
| `fetchPausedAt` | `DateTime` | no | Since when fetching is paused for this connection ([`pauseFetching`](operations.md#pausefetching-and-resumefetching)). Absent: the drone fetches. |

`connect` fills `ownerId`, `address`, `status`, `statusBefore`, `statusAt`, `generation`,
`importSince`, `importState` and, if given, `label`. The drone fills the rest through its
operations.

Display texts: name `{ $address }`, description "Connection to a Microsoft 365 mailbox, in a room".

### Connection status

| Stored value | Display | Meaning |
|---|---|---|
| `getrennt` | Disconnected | After a disconnect, or after a first sign-in that did not succeed. While the connection carries [`ForgetToken`](#forgettoken), the drone still has to drop the token; `mail` refuses the connection already. |
| `anmeldung` | Signing in | A sign-in is running. |
| `verbunden` | Connected | The drone holds a valid token for the current `generation`. Fetching and deposits are possible. |
| `abgelaufen` | Expired | The token is no longer valid, or the drone has no entry for it. |
| `fehler` | Error | Renewing the token failed repeatedly for another reason than expiry. |
| `trennen`, `entfernen` | Disconnecting, Removing | No longer set since 0.5.0. The update turns them into `getrennt` with `ForgetToken`. |

Transitions: [operations.md](operations.md#state-machine-of-a-connection).

### `ForgetToken`

Work for the drone, attached to a connection by `disconnect`, `remove` and `connectionState`: drop
its token. `forgotten` takes it off.

| Field | Value |
|---|---|
| `requestedAt` | when it was asked for |
| `then` | `keep` the connection, or `delete` it |

It is a processing type of the kernel (`@retries(20)`, failure context `postzugang:forget`). The
kernel counts the attempts the drone reports, waits longer after each one, and after the twentieth,
about 14 hours, attaches `postzugang:ForgetTokenFailure`: the connection then stands in the failure
list of the administrators, and the drone leaves it alone until somebody retries it. Discarding is
refused (`pz.token_not_dropped`), because the token would stay in the drone unnoticed;
[`forceRemove`](operations.md#forceremove) is the way out when the drone is gone for good.

Only the drone and the carrier may read this type. Whoever could read it and write the connection could
lock the work by its filter, and an expired lock counts as a failed attempt.

### `FetchCheck` and `DroneCheck`

They watch the fetching. Both are processing types of the kernel (`@retries(1)`, failure context
`postzugang:fetch`) that stay attached; nobody works them off. The schedule
[`checkFetching`](operations.md#schedule-checkfetching) compares their times and reports a standstill of
six hours as a failure.

| Type | On | Field | Value |
|---|---|---|---|
| `FetchCheck` | a connection, from its first sign-in on | `okAt` | when the drone last said that fetching is in order, or the last sign-in, or when fetching was resumed |
| `DroneCheck` | the settings | `contactAt` | the last word of the drone |
| | | `backAt` | when it came back after a silence of at least three hours, or was named with `setDrone` |
| | | `checkedAfter` | where the next run of `checkFetching` goes on, when the last one did not get through |
| | | `checkedAt` | about when `checkFetching` last ran, noted once an hour |

A silent drone is one failure, on the settings, not one per connection. After its return the
connections get six hours before they count again. The failure stays in the list until somebody retries
it, also when fetching has recovered by itself; if it has not, the next run reports it again. Discarding
is refused (`pz.still_watched`): the watch would end unnoticed. Only the carrier reads these types.

### Fetch state

| Stored value | Display | Meaning |
|---|---|---|
| `aus` | Off | Nothing reported yet. |
| `läuft` | Running | A pass over the folders has not reached its end. |
| `fertig` | Up to date | The last pass reached the end without open errors. |
| `fehler` | Error | See `importError`. |

The display key of `läuft` is `postzugang-Connection-importState-laeuft`: Fluent keys are ASCII,
and the UI element `postzugang-value` writes umlauts of a value as `ae`, `oe`, `ue`, `ss`.

## `postzugang:SignIn`

A sign-in by device code, asked for by a person. It lies in the own room of that person, so only
that person, the administrators and the drone see the code.

| Attribute | Value type | Required | Meaning |
|---|---|---|---|
| `connection` | `Ref<Connection, "signIns">` | yes | The connection to sign in. |
| `requestedById` | `string`, `@indexed` | no | Account id of the person who started the sign-in. Only this person may cancel it. |
| `requestedBy` | `Ref<PersonAccount, "postzugangSignIns">` | no | No longer set (before 0.8.0). `setup` turns it into `requestedById`. |
| `status` | `Enum`, `@indexed` | yes | See [Sign-in status](#sign-in-status). |
| `requestedAt` | `DateTime` | yes | When the sign-in was started. Counts for the limit of 5 sign-ins per person and hour. |
| `codeKind` | `Enum<"ms-devicelogin">` | no | Names the fixed link the view shows (`https://microsoft.com/devicelogin`). No link comes from the drone. |
| `userCode` | `string` | no | The device code, 4 to 16 characters `A-Z`, `0-9`, `-`. Cleared when the sign-in ends. |
| `expiresAt` | `DateTime` | no | Until when the code is valid; at most 15 minutes after `signInCode`. |
| `result` | `string` | no | Why the sign-in ended, as compact JSON `{"class":"…","code":"…"}`. |

Display texts: name "Sign-in { $status }", description "Sign-in by device code".

### Sign-in status

| Stored value | Display | Open | Meaning |
|---|---|---|---|
| `wartet` | Waiting | yes | The drone has not taken the sign-in yet. |
| `angefordert` | Requesting code | yes | The drone took it and starts DavMail. |
| `code` | Enter the code | yes | The code is ready (`userCode`, `expiresAt`). |
| `fertig` | Done | no | The sign-in succeeded. |
| `abgelaufen` | Expired | no | The code ran out, the sign-in waited too long, or the drone restarted. |
| `abgelehnt` | Refused | no | The drone discarded the sign-in (`result`). |
| `abgebrochen` | Cancelled | no | Cancelled by the person, or the connection was disconnected or removed. |

Transitions: [operations.md](operations.md#state-machine-of-a-sign-in).

## `postzugang:Config`

The settings of the module in the tenant. Exactly one object, made by `setup` on activation, found
by `purpose`.

| Attribute | Value type | Required | Meaning |
|---|---|---|---|
| `purpose` | `string`, `@unique` | yes | Always `settings`. |
| `drone` | `Ref<DroneAccount, "postzugangDrone", "0..1">` | no | The drone account whose reports count. Set by `setDrone`. |
| `msTenant` | `string` | no | No longer used: not set and not checked. |

Display texts: name "Mail access settings", description "Drone and Microsoft directory of the
tenant".

## Aspect `connections`

The view "Connections". Every person sees the connections they may read, by the rights of their
rooms, each with the sign-ins they may read (their own; administrators and the drone read all).

| Node | Entry | Attributes | Tabs and sub-nodes |
|---|---|---|---|
| `postzugang:Connection` | `generation >= 0` (all connections) | `address`, `label`, `status`, `connectedAt`, `lastError`, `revokeHint`, `importSince`, `importState`, `importAt`, `importError`, `fetchPausedAt` | tab `signIns` (path `signIns`; columns `status`, `userCode`, `expiresAt`, `requestedAt`); sub-node `signIns` |
| `postzugang:SignIn` | — | `status`, `codeKind`, `userCode`, `expiresAt`, `result` | — |

The UI templates (`ui/postzugang.html`) show buttons for `signIn`, `pauseFetching` or `resumeFetching`, `disconnect` and `remove` on a
connection and `cancelSignIn` on an open sign-in. While a connection is in `anmeldung` or
carries `ForgetToken` (which the page then says), or a sign-in is open, the node is shown again every 5 seconds, for at most 20
minutes. The page `postzugang` holds the form for `connect`.

## Filters

| Name | Type | Expression | Used by |
|---|---|---|---|
| `signInsOpen` | `postzugang:SignIn` | `status in ('wartet', 'angefordert', 'code') and _frozen = false` | Sign-ins the drone has to work on. |
| `tokensToForget` | `postzugang:ForgetToken` | `requestedAt.exists()` | The drone, as `@postzugang:tokensToForget` in a lock by filter: connections whose token it has to drop. The lock leaves out failed work and work waiting for its next attempt. |
| `connectionsAtWork` | `postzugang:Connection` | `(status = 'anmeldung' or (status = 'verbunden' and not(fetchPausedAt.exists()))) and _frozen = false` | Connections the drone works on: with a sign-in running, or connected with fetching on. For views and other modules; the drone does not use it. |
| `connectionsToFinish` | `postzugang:Connection` | `(not(importSince.exists()) or status in ('trennen', 'entfernen') or owner.exists()) and _frozen = false` | The schedule `finishSetup`: what `setup` left alone in closed rooms. |
| `spacesToFinish` | `postzugang:Space` | `owner.exists() and _frozen = false` | The same, own rooms. |
| `signInsToFinish` | `postzugang:SignIn` | `requestedBy.exists() and _frozen = false` | The same, sign-ins. |

## Rooms

| Room | Made by | Holds |
|---|---|---|
| `postzugang` | The kernel, as the module's room (`rooms` in `module.ts`) | The settings object. Parent of the persons' rooms. |
| A person's room, a `base:Room` named `Postzugang` | `connect` or `signIn`, on the person's first call | One `postzugang:Space`, the person's sign-ins and the assignment of `owner` to the person. It lies in the room `postzugang`. |
| Any room of the tenant that no module declares and that is not the own room of another person | The person, chosen at `connect` | Connections. The kernel checks `create@postzugang:Connection` on it. |

## Task "sign in again"

When a connection becomes `abgelaufen` or `fehler`, only a person can help. The module then attaches
`tasks:Task` to the connection (see "Tasks from other modules" in the documentation of `tasks`).

| Field | Value |
|---|---|
| `subject` | `Postfach <address>: neu anmelden` |
| `status` | `open` |
| `origin` | `postzugang` |
| `assignees` | the person who connected the mailbox (`ownerId`) |
| `role` | `postzugang:processOwner`, only when that person has no active account; then nobody is assigned |

- A connection carries at most one task. A sign-in that is cancelled or fails leaves it.
- `signInDone`, `disconnect` and `remove` take it off, together with every link at it.
- Whoever may write `tasks:Task` there works on it: status, notes, dates, assignees. It takes no
  recurrence and no `tasks:Deadline`. Only the module attaches it and takes it off (hook [`checkWrite`](operations.md#hook-checkwrite)).
- Closing it does not replace the sign-in. The schedule [`checkTasks`](operations.md#schedule-checktasks)
  opens it again and gives it a new responsible when the assigned accounts are no longer active.
- Do not hang subtasks under it. A subtask without a room of its own keeps the kernel from taking the
  task off (`object.last_room`), and with it the sign-in, `disconnect` and `remove`, until the
  subtask is moved or deleted.
- From `tasks` 0.9 the kernel also places the connection in the task tray of each assignee. There
  the assignee reads the task and works on it, and the deputy of an absent assignee reads it: the
  subject names the address of the mailbox. Neither reads `postzugang:Connection` through the tray,
  and `checkWrite` refuses deleting the connection from there. Up to `tasks` 0.8 being assigned
  gives no right by itself: the person sees the task only through a profile that reads `tasks:Task`
  in the room of the connection. The module gives none to `connector`, because it would show every
  task of the room.

## Task "revoke the access"

A token the drone has not dropped within 24 hours may still be valid. The person can end it at
Microsoft. The schedule `checkTasks` then attaches a task with the subject
`Postfach <address>: Zugriff bei Microsoft entziehen`, for the same people as "sign in again". It
also comes when the drone does not run at all. Once it is closed it stays closed. `forgotten` takes it off.

## Profiles

| Profile | For | Rights | Room |
|---|---|---|---|
| `owner` | People, assigned by the module (`assign: "data"`) | `read` on `Space`, `Connection`, `SignIn` | that of the assignment: the person's own room |
| `connector` | People who connect mailboxes | `create`, `read`, `write` on `Connection`; `read` on `base:Room` | that of the assignment and below |
| `admin` | Tenant administrators | `read` on `Space`, `Connection`, `SignIn`, `Config` in `postzugang`; `read` on `Connection` in `root`; `write` on `Config` in `postzugang`; `read` and `delete` on `ForgetTokenFailure`, `FetchCheckFailure` and `DroneCheckFailure` in `root` (the failure list and its retry) | `postzugang`, `root` |
| `processOwner` | People who look after connections without an active person | `read` on `Connection` and on `tasks:Task` (every task of the tenant, also those people made for themselves) | `postzugang`, `root` |
| `signer` | The drone account | `read` on `Space`, `Connection`, `SignIn`, `Config` in `postzugang`; `read` on `Connection` in `root`; `read` and `write` on `ForgetToken` in both (to lock the work and to report failed attempts) | `postzugang`, `root` |
| `keeper` | The carrier `postzugang:system` (`selfService`) | `read`, `create`, `write`, `delete`, `place`, `remove` on all four types in `postzugang`; `read`, `create`, `write`, `place`, `remove` on `base:Room` in `postzugang`; `read`, `create`, `write`, `delete` on `Connection` and `SignIn` in `root`; `read`, `create`, `write`, `delete` on `ForgetToken` and `tasks:Task` in both; `read`, `create`, `write`, `delete` on `FetchCheck` in both and on `DroneCheck` in `postzugang`; `read` and `delete` on `ForgetTokenFailure` and `FetchCheckFailure` in both and on `DroneCheckFailure` in `postzugang`; `create` on `mail:Mailbox` and `dms:Channel` in both (for `makeMailbox`: a mailbox is created with its channel part); `read` on `base:Assignment` in `postzugang`; `read` on `base:Room`, `base:Registered`, `base:Carrier`, `base:Account`, `base:PersonAccount`, `base:DroneAccount` in `root` | `postzugang`, `root` |
| `granter` | The carrier `postzugang:assigner` (`selfService`) | `grant` on `base:Assignment`; `read` on `Space`, `Connection`, `SignIn` | `postzugang` |

Short names stand for `postzugang:<Type>`.

What the rights mean in the operations:

- `create` of `connector` on a room is what `connect` asks the kernel (`may(room,
  "create@postzugang:Connection")`).
- `write` of `connector` on a connection marks who may operate it (`signIn`, `pauseFetching`, `resumeFetching`,
  `disconnect`, `remove`). Direct writes are still refused by the hook.
- `read` on `base:Room` lets the form list the rooms; the kernel answers `may` on a room only for
  whoever can read it.
- `write` of `admin` on `Config` marks the administrators for `setDrone`, `remove` and
  `forceRemove` (`may(config, "write@postzugang:Config")`). Tenant administrators (`base:admin`)
  count as well. The drone (`signer`) only reads `Config` and is therefore no administrator.

`owner` and `connector` name no room in their rights, so they act at the room of the assignment and
below; assigned without a room they give nothing. No profile carries a condition. On `keeper`,
`create` on `mail:Mailbox` and `dms:Channel` is there because `mail:createConnectionMailbox` asks its
caller for it at the connection. It acts in every room, because a connection may lie in any working
room; the carrier uses it only in `makeMailbox`. Up to 0.14.0 the drone (`signer`) held it.

## Carrier

| Carrier | Profiles | Use |
|---|---|---|
| `system` (identity `postzugang:system`) | `keeper` | Every operation names it in `impersonates`. The operations decide who may act, then read and write as the carrier. |
| `assigner` (identity `postzugang:assigner`) | `granter` | Creates the assignment of `owner`, in `connect`, `signIn` and `setup`. The kernel lets nobody hand on more than they hold; therefore it holds exactly the rights of `owner`. |

## Settings type

The settings are the type `postzugang:Config` above. Nobody writes it directly: `setup` creates it,
`setDrone` changes `drone`. Setup steps for administrators are in the
[tenant administrator guide](../tenant-admin/README.md#the-settings-postzugangconfig).
