# Operations

Every operation is called as `POST /v1/modules/postzugang/ops/{op}` with a JSON object as body,
and answers a JSON object. Parameters that are not JSON count as none. Every operation declares
`impersonates: ["system"]`: it checks the caller first, then reads and writes as the carrier
`postzugang:system`.

## Common rules

- **Errors** have the kernel's form `{"error_id", "description", "params", "hint", "status"}`.
  The module's own codes start with `pz.`. Without a stated status a module error answers 422.
  Errors of the kernel (for example `version.changed`, `rights.denied`) pass through unchanged.
- **Versions.** Orders that change a connection or a sign-in carry `expectVersions` for the
  objects they decided on. A concurrent operation on the same object makes the order fail with
  `version.changed` (409) instead of the last writer winning; `remove`, `forceRemove`, `pauseFetching` and
  `resumeFetching` answer `pz.busy` (409) instead.
- **Not found.** "Does not exist" and "not yours" get the same answer: `pz.not_found` (404),
  params `{id}`.
- **Persons.** The operations for people require a person account (`base:PersonAccount`) that is
  not deactivated. Otherwise `pz.person_required` (403).
- **The drone.** The drone operations require the caller to be the account named in
  `Config.drone`. Otherwise `pz.not_the_drone` (403).
- **Settings missing.** If the settings object or the module room is missing:
  `pz.not_set_up` (409).
- **Parameter errors** are `pz.bad_params` (422) with `params.param` naming the parameter.
- **Unknown operation:** `pz.unknown_operation` (422).
- **Times** are RFC 3339 strings in UTC, written with seconds precision.
- **Error values.** Where an operation takes `error: {class, code}`, the module stores it as
  compact JSON `{"class":"…","code":"…"}`. Each part is filtered to letters, digits, `.`, `_`,
  `-` and cut at 64 characters. A missing class becomes `drone`, a missing code `pz.unknown`.

## Overview

| Operation | Caller | Purpose |
|---|---|---|
| [`connect`](#connect) | Person with `create` on the room | Create a connection and start a sign-in. |
| [`signIn`](#signin) | Person with `write` on the connection | Start a new sign-in. |
| [`cancelSignIn`](#cancelsignin) | Person who started the sign-in | Cancel an open sign-in. |
| [`pauseFetching`](#pausefetching-and-resumefetching) | Person with `write` on the connection, its creator, or an administrator | Stop fetching; the token stays. |
| [`resumeFetching`](#pausefetching-and-resumefetching) | Person with `write` on the connection | Fetch again, without a new sign-in. |
| [`disconnect`](#disconnect) | Person with `write` on the connection, or its creator | Have the drone drop the token. |
| [`remove`](#remove) | Person with `write` on the connection, its creator, or an administrator | Drop the token, then delete the connection. |
| [`forceRemove`](#forceremove) | Administrator | Delete a connection the drone has not confirmed for 7 days, or a frozen one. |
| [`setDrone`](#setdrone) | Administrator | Name the drone account. |
| [`signInStart`](#signinstart) | The drone | Take a waiting sign-in. |
| [`signInCode`](#signincode) | The drone | Report the device code. |
| [`signInDone`](#signindone) | The drone | Report a successful sign-in. |
| [`signInFailed`](#signinfailed) | The drone | Report a failed sign-in. |
| [`connectionState`](#connectionstate) | The drone | Report that a token is no longer usable. |
| [`forgotten`](#forgotten) | The drone | Report that the token is dropped. |
| [`makeMailbox`](#makemailbox) | The drone | Have `mail` make the mailbox of a connection. |
| [`mailboxCreated`](#mailboxcreated) | The drone | Record the mailbox at `mail`. |
| [`importState`](#importstate) | The drone | Report the state of fetching. |
| [`alive`](#alive) | The drone | Say that it is there and which connections it fetches without trouble. |
| [`checkWrite`](#hook-checkwrite) | The kernel (hook) | Refuse direct writes. |
| [`setup`](#lifecycle-setup) | The kernel (activate, upgrade) | Bring the stock up to date, create the settings. |
| [`finishSetup`](#schedule-finishsetup) | The kernel (schedule) | Do what `setup` left out in closed rooms. |
| [`expireSignIns`](#schedule-expiresignins) | The kernel (schedule) | End sign-ins that ran out. |
| [`deleteEndedSignIns`](#schedule-deleteendedsignins) | The kernel (schedule) | Delete sign-ins that ended long ago. |
| [`checkTasks`](#schedule-checktasks) | The kernel (schedule) | Keep the tasks of expired connections open and assigned. |
| [`checkFetching`](#schedule-checkfetching) | The kernel (schedule) | Bring a standstill of fetching into the failure list. |

"Administrator" means: a person who holds `write` on `postzugang:Config` (profile `admin`;
tenant administrators count as well). See [types.md](types.md#profiles).

## Operations for people

### `connect`

```json
{"room": "<room id>", "address": "name@example.org", "importSince": "2026-11-04T00:00:00Z", "label": "Accounting"}
```

| Parameter | Required | Rule |
|---|---|---|
| `room` | yes | Id of the room for the connection. |
| `address` | yes | Sign-in name of the mailbox. Trimmed and written in lower case. Must match the pattern below. |
| `importSince` | yes | RFC 3339 time, not in the future. |
| `label` | no | Control characters removed, cut at 200 characters, trimmed; empty counts as missing. |

Address pattern: at most 254 characters, exactly one `@`; before it `a-z`, `0-9`, `.`, `_`, `%`,
`+`, `-` (not empty); after it `a-z`, `0-9`, `.`, `-`, with at least one dot, not starting or
ending with a dot. The drone is stricter: it refuses `%` (see
[drone-protocol.md](drone-protocol.md#sign-in-by-device-code)).

Caller: a person for whom the kernel answers `may(room, "create@postzugang:Connection")`. The
address need not be the caller's own.

Checks, in this order:

1. Person, else `pz.person_required` (403).
2. `room` given, else `pz.bad_params`.
3. Address valid, else `pz.bad_address` (422).
4. `importSince` readable and not in the future, else `pz.bad_params`.
5. Right on the room, else `pz.not_allowed` (403), params `{room}`; then the room is neither one that a
   module declares (`base:Registered`) nor the own room of another person, else `pz.bad_room` (422).
6. Fewer than 5 sign-ins requested by the caller in the last hour, else `pz.too_many_signins`
   (409), params `{limit: 5}`.
7. A drone named in the settings, else `pz.no_drone` (409).
8. No connection with this address in the tenant, else `pz.mailbox_connected` (409). Exception: an
   existing connection with `generation = 0` and status `getrennt` (never connected, sign-in ended)
   does not hold the address. It is deleted in the same order, with its sign-ins, whoever calls.

State changes, in one order:

- On the caller's first call: a `base:Room` named `Postzugang` in the room `postzugang`, a `postzugang:Space` in it with `ownerId` = caller and `room` = the new room. If
  the space exists but has no room: `pz.broken_space` (409).
- A connection in `room`: `status = anmeldung`, `statusBefore = getrennt`, `statusAt = now`,
  `generation = 0`, `importState = aus`, `address`, `ownerId`, `importSince`, `label`.
- A sign-in in the caller's own room: `status = wartet`, `requestedAt = now`,
  `requestedById` = caller; `connection` linked.

After that, in the same transaction, as `postzugang:assigner`: the assignment of `owner` to the caller at
the own room, unless it is there.

Answer: `{"connection": "<id>", "signIn": "<id>"}`.

### `signIn`

```json
{"id": "<connection id>"}
```

Caller: a person with `may(id, "write@postzugang:Connection")`. Who only reads the connection gets
`pz.not_allowed` (403), anyone else `pz.not_found`.

| Status of the connection | Result |
|---|---|
| `anmeldung` | `pz.sign_in_running` (409), params `{connection}` |
| any, with `ForgetToken` | `pz.busy` (409), params `{connection}` |
| `getrennt`, `verbunden`, `abgelaufen`, `fehler` | New sign-in |

Then the limit of 5 sign-ins per hour (`pz.too_many_signins`) and the named drone (`pz.no_drone`)
are checked as in `connect`.

State changes: the connection gets `status = anmeldung`, `statusBefore` = the status before,
`statusAt = now`. A new sign-in `wartet` in the caller's own room (created if missing), as in
`connect`. A connection in `anmeldung` is not `verbunden`: the drone neither fetches nor deposits
for it until the sign-in ends.

Answer: `{"connection": "<id>", "signIn": "<id>"}`.

### `cancelSignIn`

```json
{"id": "<sign-in id>"}
```

Caller: the person in `requestedById`. Anyone else gets `pz.not_found`.

- If the sign-in is no longer open, nothing changes. Answer `{"signIn": "<id>", "status": "<current>"}`.
- Otherwise the sign-in becomes `abgebrochen`, `userCode` is cleared, `result` is
  `{"class":"user","code":"pz.cancelled"}`. If the connection is in `anmeldung`, it goes back to
  `statusBefore` (or `getrennt`).

Answer: `{"signIn": "<id>", "status": "abgebrochen"}`.

### `pauseFetching` and `resumeFetching`

```json
{"id": "<connection id>"}
```

`pauseFetching`: a person with `write` on the connection, the person whose account id is `ownerId`, or
an administrator. It sets `fetchPausedAt` and `importAt` to now, `importState = aus` and `importError = null`. The
status, the token, sign-ins and deposits stay as they are. `resumeFetching`: only a person with `write`
on the connection. It clears `fetchPausedAt` and, when the connection is `verbunden`, sets
`FetchCheck.okAt = now`, so that the watch over a standstill starts anew (also when a new sign-in runs
that can go back to `verbunden`). When the drone writes the connection at the same moment, both answer
`pz.busy` (409); try again. Both work in every status,
and a call that changes nothing is no error.

While `fetchPausedAt` is set, `importState` and `alive` write nothing to the connection,
[`checkFetching`](#schedule-checkfetching) does not count it, and the filter
[`connectionsAtWork`](types.md#filters) leaves it out. A new sign-in does not end the pause.

The drone has to be 0.8.0 or later: an older one does not know the pause and goes on fetching.

Answer: `{"connection": "<id>", "fetching": false}`, or `true` from `resumeFetching`.

### `disconnect`

```json
{"id": "<connection id>"}
```

Caller: a person with `write` on the connection, or the person whose account id is `ownerId`, also
without the write right. Anyone else gets `pz.not_found`.

- While the connection carries [`ForgetToken`](types.md#forgettoken), nothing changes.
- Otherwise every open sign-in of the connection becomes `abgebrochen` with `result`
  `{"class":"user","code":"pz.disconnected"}`, and the connection becomes `getrennt`
  and carries `ForgetToken` with `then = keep`. The task ["sign in again"](types.md#task-sign-in-again) is taken off.

The drone then drops the token and reports [`forgotten`](#forgotten). Until then `signIn` answers
`pz.busy`.

Answer: `{"connection": "<id>", "status": "getrennt"}`.

### `remove`

```json
{"id": "<connection id>"}
```

Caller: as for `disconnect`, or an administrator.

- While it carries `ForgetToken` with `then = delete`, nothing changes.
- With `then = keep`, `then` becomes `delete`; `requestedAt` stays.
- Otherwise every open sign-in becomes `abgebrochen` with `result`
  `{"class":"user","code":"pz.removed"}`, and the connection becomes `getrennt` and carries
  `ForgetToken` with `then = delete`.
- While the drone holds its lock on the connection: `pz.busy` (409); try again in a moment.
- When a living object points at the connection or one of its sign-ins with a reference that protects it (a task or a document of `dms` that only concerns it does not):
  `pz.referenced` (409), and nothing changes. `fields` in the params names the fields (`<type>.<field>`) that the module
  can read, not the objects; `moreHidden` says that there are others, of modules it does not read.
  `GET /v1/objects/{id}/blockers` lists those the caller reads; `disconnect` works. The task on the connection and its subtasks do not count.

The drone drops the token and reports `forgotten`; the module then deletes the connection.

Answer: `{"connection": "<id>", "status": "getrennt", "removing": true}`.

### `forceRemove`

```json
{"id": "<connection id>"}
```

Caller: an administrator. Anyone else gets `pz.not_found`.

The connection must carry `ForgetToken` with `requestedAt` at least 7 days ago, also when the drone
has given up and the failure is in the failure list; or it is frozen, then at once, because nothing
can be written there and `remove` answers `object.frozen`. Otherwise `pz.not_stuck` (409), params
`{status}`. A living object that points at the connection or a sign-in with a reference that protects it holds it: `pz.referenced` (409).

State changes: the sign-ins of the connection and the connection are deleted. A deleted object holds
no unique value, so the mailbox can be connected again.

The drone may still hold an entry for the connection. It drops it during reconciliation (see
[drone-protocol.md](drone-protocol.md#reconciliation)).

Answer: `{"connection": "<id>", "deleted": true}`.

### `setDrone`

```json
{"account": "<drone account id>"}
```

Caller: an administrator. Otherwise `pz.admin_required` (403).

| Error | Status | When |
|---|---|---|
| `pz.bad_params` | 422 | `account` missing |
| `pz.not_found` | 404 | No such account |
| `pz.not_a_drone` | 422 | The account carries no `base:DroneAccount` |

State changes: `Config.drone` is unlinked and linked to `account`. Repeating it replaces the drone.

Answer: `{"drone": "<account id>"}`.

## Operations for the drone

All of them require the named drone (`pz.not_the_drone`, 403). A drone operation on an object that
does not exist answers `pz.not_found`. `pz.wrong_state` (409) has params `{id, status}` and the
hint to drop the sign-in process and its token.

### `signInStart`

```json
{"id": "<sign-in id>"}
```

The sign-in must be `wartet` and its connection `anmeldung`; otherwise `pz.wrong_state` (with the
status that did not fit).

State change: the sign-in becomes `angefordert`.

Answer:

| Field | Content |
|---|---|
| `signIn`, `status` | The sign-in id, `angefordert` |
| `connection` | Connection id |
| `address` | `Connection.address` |
| `generation` | `Connection.generation` before this sign-in |
| `owner` | `Connection.ownerId` |
| `login`, `name` | Login and name of the person in `requestedById`, for the notice mail (the drone reads no accounts) |
| `roomName` | Name of the connection's room, for the notice mail |
| `mailbox` | `Connection.mailbox`, if set |

### `signInCode`

```json
{"id": "<sign-in id>", "codeKind": "ms-devicelogin", "userCode": "ABCD1234", "expiresAt": "2026-12-04T10:15:00Z"}
```

| Check | Error |
|---|---|
| Sign-in in `angefordert` (a code is reported once) | `pz.wrong_state` (409) |
| `codeKind` is `ms-devicelogin` | `pz.bad_code_kind` (422) |
| `userCode` has 4 to 16 characters `A-Z`, `0-9`, `-` | `pz.bad_user_code` (422) |
| `expiresAt` after now | `pz.code_expired` (422) |

`expiresAt` is capped at now plus 15 minutes; missing or unreadable, it is now plus 15 minutes.

State change: the sign-in becomes `code` with `codeKind`, `userCode`, `expiresAt`.

Answer: `{"signIn": "<id>", "status": "code", "expiresAt": "<time>"}`.

### `signInDone`

```json
{"id": "<sign-in id>", "msTenant": "<directory GUID>", "oid": "<object id>", "account": "name@example.org"}
```

| Check | Error |
|---|---|
| Sign-in in `code` and now not after `expiresAt` | `pz.wrong_state` (409) |
| Connection in `anmeldung` | `pz.wrong_state` (409) |
| `account` (trimmed, lower case) equals `Connection.address` | `pz.account_mismatch` (422) |
| `msTenant` is a GUID (lower case after trimming); `oid` has 1 to 64 characters `A-Z`, `a-z`, `0-9`, `-` | `pz.bad_params` (422) |
| If the connection already has `msTenant` and `signedInOid`, both equal the reported ones | `pz.other_account` (422) |

Any Microsoft directory is accepted at the first sign-in. After that a connection stays with its
first Microsoft account; a new account needs a new connection.

State changes, in one order: the connection gets `status = verbunden`, `statusAt`, `generation + 1`,
`msTenant`, `signedInOid`, `signedInAs = account`, `connectedAt`, `checkedAt`, `lastError = null`,
`revokeHint = false`. The sign-in becomes `fertig`, `userCode` is cleared. The task
["sign in again"](types.md#task-sign-in-again) is taken off, if there is one.

Answer: `{"connection": "<id>", "status": "verbunden", "generation": <new generation>}`.

### `signInFailed`

```json
{"id": "<sign-in id>", "status": "abgelehnt", "error": {"class": "target", "code": "pz.upn_differs"}}
```

`status` must be `abgelaufen` or `abgelehnt` (`pz.bad_params`).

- If the sign-in is no longer open, nothing changes. Answer `{"signIn": "<id>", "status": "<current>"}`.
- Otherwise the sign-in gets `status`, `result` = the error value, `userCode = null`. If the
  connection is in `anmeldung`, it goes back to `statusBefore` (or `getrennt`) with `lastError` =
  the error value.

Answer: `{"signIn": "<id>", "status": "<status>"}`.

The codes the drone sends are listed in the
[operator guide](../operator/README.md#sign-in-field-result-of-the-sign-in-lasterror-of-the-connection).

### `connectionState`

```json
{"id": "<connection id>", "status": "abgelaufen", "error": {"class": "auth", "code": "invalid_grant"}}
```

| `status` | Effect |
|---|---|
| missing | `checkedAt = now`, in every status. |
| `abgelaufen`, `fehler`, `trennen` | Only from `verbunden`: `status`, `statusAt`, `lastError` = the error value. `trennen` sets `getrennt` and attaches `ForgetToken` (`then = keep`). In any other status nothing changes. `abgelaufen` and `fehler` attach the task ["sign in again"](types.md#task-sign-in-again) in the same order. |
| other | `pz.bad_params` |

Answer: `{"connection": "<id>", "status": "<status now>"}`.

### `forgotten`

```json
{"id": "<connection id>"}
```

The caller presents its lock on the connection (header `I3cm-Lock`). While a failure is open, `keep`
is refused by the kernel (`integrity.violated`): the failure needs `ForgetToken`. A retry in the failure
list clears that.

| `ForgetToken` on the connection | Effect | Answer |
|---|---|---|
| `then = keep` | `ForgetToken` and a task taken off, `revokeHint = true` | `{"connection": "<id>", "status": "getrennt"}` |
| `then = delete` | Sign-ins and connection deleted | `{"connection": "<id>", "deleted": true}` |
| none | `pz.wrong_state` (409), hint to keep the token | — |

### `makeMailbox`

```json
{"id": "<connection id>"}
```

Since 0.14.1. Calls `mail:createConnectionMailbox` for the connection as the carrier
`postzugang:system` and passes on its answer (`mailbox`, `created` and others). An id that is no
connection the drone reads gives `pz.not_found` (404). Errors of `mail` and of the kernel pass through
unchanged, among them `mail.connection_not_ready` (not connected), `mail.connection_unplaced`,
`mail.connection_mismatch`, `rights.denied` and `version.changed` (two calls at once: call again). The carrier holds `create` on
`mail:Mailbox` and `dms:Channel`, which `mail` asks for; the drone does not. It changes nothing at
the connection: the drone reports the id with `mailboxCreated`.

### `mailboxCreated`

```json
{"id": "<connection id>", "mailbox": "<mail:Mailbox id>"}
```

`mailbox` must have 1 to 64 characters `A-Z`, `a-z`, `0-9`, `-`, `_` (`pz.bad_params`).

| `Connection.mailbox` | Effect |
|---|---|
| empty | Set to `mailbox`. |
| equal | Nothing changes. |
| different | `pz.mailbox_differs` (409). The first id stays. |

Answer: `{"connection": "<id>", "mailbox": "<id>"}`.

### `importState`

```json
{"id": "<connection id>", "state": "fehler", "error": {"class": "import", "code": "pz.import_refused"}}
```

`state` must be `läuft`, `fertig` or `fehler` (`pz.bad_params`).

State change: `importState = state`, `importAt = now`, `importError` = the error value with
`fehler`, otherwise `null`. The status of the connection does not change. While fetching is
[paused](#pausefetching-and-resumefetching) nothing changes, and the answer names `aus`.

Answer: `{"connection": "<id>", "importState": "<state>"}`.

### `alive`

```json
{"connections": ["<connection id>"]}
```

The drone calls it about once an hour, also without connections. It names at most 50
(`pz.bad_params`) whose fetching is in order or paused on purpose.

State change: `contactAt = now` on the settings, unless that was less than 10 minutes ago; with
`backAt = now` after a silence of at least three hours. `okAt = now` on every connection named that is
`verbunden`, not paused and not frozen; others are left out without an error. Frozen settings are not written. See
[`FetchCheck` and `DroneCheck`](types.md#fetchcheck-and-dronecheck).

Answer: `{"connections": [<ids noted>]}`.

## Hook `checkWrite`

Phase `before`, on `create`, `update` and `delete` of all four types, and on `link` and `unlink`
of the ends `Space.owner`, `Space.room`, `Connection.owner`, `SignIn.connection`,
`SignIn.requestedBy` and `Config.drone`.

The carrier `postzugang:system` passes. Every other identity, administrators included, gets
`pz.write_via_operations` (403), params `{type, on}`.

The task on a connection is the exception. An `update` passes that writes only `tasks:Task`, and of it
only `status`, `description`, `waitingFor`, `due`, `dueDate`, `deferredTo`, `followUpAt`, `plannedAt`,
`doneAt`, `advancedAt` and `escalatedAt`; the kernel then checks the right to write `tasks:Task`. The
hook also runs on `attach` and `detach` at a connection and at the settings and refuses `tasks:Task`,
`tasks:Deadline` and the types of `postzugang` there. The other types of `tasks` pass: they are the records
that module keeps on a task itself (`tasks:Open`, `tasks:Escalation`). The hook does not see links between tasks. Taking `ForgetToken` off,
which is what "discard" in the failure list does, answers `pz.token_not_dropped` (409); taking
`FetchCheck` or `DroneCheck` off answers `pz.still_watched` (409). The failure types of the module pass:
the kernel writes them, and it refuses everybody else itself.

A `move` of an object triggers no hook.

## Lifecycle `setup`

Runs on `activate` and `upgrade`, only as the carrier (`pz.system_only`, 403, for anyone else).

It works in sections of at most 20 connections, 50 spaces or 50 sign-ins. Until it is through it answers `{"more": true, "state": …}`,
and the kernel calls it again with this `state`. A section that runs twice does no harm.

1. Every connection without `importSince` gets `importSince = now` and `importState = aus`: an
   update fetches only mails from the update on. A connection in `abgelaufen` or `fehler`, also one
   with a new sign-in running, gets the task ["sign in again"](types.md#task-sign-in-again); one it
   already carries is put in order as [`checkTasks`](#schedule-checktasks) does. A connection in
   `trennen` or `entfernen` (before 0.5.0) becomes `getrennt` with [`ForgetToken`](types.md#forgettoken);
   `requestedAt` is the time it got that status. A connection in `verbunden`, also
   one with a new sign-in running, that has no `FetchCheck` gets one, with `okAt = now`.
   The reference `Connection.owner` from before 0.8.0 is taken off. Frozen connections stay as they are.
2. For every `Space` the reference `owner` from before 0.8.0 becomes `ownerId`. Then the assignment of `owner` to its person at its room is created, unless it is
   there. A space without a person or a room, or of a deactivated or deleted account, is counted as skipped.
3. For every `SignIn` the reference `requestedBy` from before 0.8.0 becomes `requestedById`. Frozen
   spaces and sign-ins keep their references.
4. If no `Config` with `purpose = settings` exists, it creates one in the room `postzugang`.
   Settings without `DroneCheck` get one, unless they are frozen: the drone has its time from now on.

What lies in a closed room (protected against writing) stays as it is; a space there is counted as skipped.
The schedule [`finishSetup`](#schedule-finishsetup) does it once the room is open.

Answer: `{"config": "<id>", "created": <assignments>, "skipped": <spaces>}`.

## Schedule `finishSetup`

Runs every hour (`FREQ=HOURLY;INTERVAL=1`), only as the carrier (`pz.system_only`). It does for the
objects of earlier versions what `setup` passed over because their room was closed: connections
without `importSince`, in `trennen` or `entfernen`, or with the reference `owner`; spaces with `owner`;
sign-ins with `requestedBy`. It finds them by these leftovers, so nothing is noted anywhere. The missing
task of an expired connection comes from [`checkTasks`](#schedule-checktasks), the assignment at a
person's own room from the next `connect` or `signIn`, a missing `FetchCheck` from the first fetch in order
(`alive`). Without `importSince`, mails count from the time of this run. Usually there is nothing to do.

Answer: `{"done": <objects looked at>, "waiting": <those in a closed room>}`, with `"more": true` when
the time ran out.

## Schedule `expireSignIns`

Runs every 5 minutes (`FREQ=MINUTELY;INTERVAL=5`), only as the carrier (`pz.system_only`).

| Status of the sign-in | Ends when |
|---|---|
| `code` | `expiresAt` is missing or more than 5 minutes past |
| `wartet`, `angefordert` | `requestedAt` is missing or more than 30 minutes past (the drone is gone) |

An ended sign-in becomes `abgelaufen` with `userCode = null` and `result`
`{"class":"time","code":"pz.code_expired"}`. Its connection, if in `anmeldung`, goes back to
`statusBefore` (or `getrennt`). One run looks at up to 20 pages of 100 open sign-ins.
A frozen sign-in stays as it is, but its connection goes back after the same time, unless another
sign-in is open there; it is not in the answer. A frozen connection stays as it is.

Answer: `{"expired": [<ids>], "skipped": [<ids>]}`. `skipped` lists the sign-ins that lie in
a closed room or whose connection does; they end after the room is opened. If one cannot be written
for another reason, for example because somebody holds a lock on it, the whole run fails, as the
kernel takes back everything when an order fails; the next run tries again.

## Schedule `deleteEndedSignIns`

Runs every hour (`FREQ=HOURLY;INTERVAL=1`), only as the carrier (`pz.system_only`). It deletes
sign-ins in `fertig`, `abgelaufen`, `abgelehnt` or `abgebrochen` more than 30 days after
`requestedAt`, at most 50 per run, in one order. Connections do not change. Frozen sign-ins stay.
Those a living object points at with a reference that protects them stay, and so do those in a closed room. If one cannot be deleted for another reason, for example because
somebody holds a lock on it, the whole run fails and the next one tries again.

One run looks at up to 500, for about three seconds.

Answer: `{"deleted": [<ids>]}`.

## Schedule `checkTasks`

Runs every hour (`FREQ=HOURLY;INTERVAL=1`), only as the carrier (`pz.system_only`). It first looks at
the connections whose `ForgetToken` is older than 24 hours and attaches the task
["revoke the access"](types.md#task-revoke-the-access) where there is none. A closed one stays closed. Then it looks at the
connections in `abgelaufen` and `fehler`, and at those in `anmeldung` that come from there, and puts
their task ["sign in again"](types.md#task-sign-in-again) in order:

- Without a task it attaches one.
- A task that was closed is opened again.
- A task without a role whose assignees are all gone or deactivated goes to the person who connected
  the mailbox. If that account is not active either, it gets the role `postzugang:processOwner`,
  unless it has subtasks or belongs to a series: `tasks` refuses a role there.

One run looks at the first 500 of each kind and changes at most 20. If one of
them cannot be written, for example because somebody holds a lock on it, the whole run fails and the
next one starts from the beginning. Frozen connections stay, and so do those the carrier cannot write because they lie
only in closed rooms.

Answer: `{"changed": [<ids>]}`.

## Schedule `checkFetching`

Runs every 30 minutes (`FREQ=MINUTELY;INTERVAL=30`), only as the carrier (`pz.system_only`). Without a
connection in `verbunden`, or with settings that are frozen or lie in a closed room, it does nothing. It reports with the kernel's `fail` and `final`:

1. The last run is three hours ago or more: the kernel itself was away. It only notes the time, so the
   drone has until the next run to call `alive`.
2. The drone has not called `alive` for six hours: one failure on the settings, and nothing else.
3. Otherwise every connection in `verbunden` whose `okAt` lies six hours before the last word of the
   drone, counted from `backAt` when that is later. So a drone that falls silent is never reported as
   a standstill of its connections. `importError` goes into the log of the failure.

A connection in another status waits for a person and has a [task](types.md#task-sign-in-again)
instead. What is in the list already, paused, frozen, in a closed room, or locked by somebody is left out. One run looks at the
next 500 with an old `okAt`, for about three seconds, and reports at most 50; where it stops, the next one goes on
(`checkedAfter`). A failure counts at once, also when the run fails afterwards.

Answer: `{"failed": [<ids>]}`.

## State machine of a connection

```mermaid
stateDiagram-v2
    [*] --> anmeldung: connect
    anmeldung --> verbunden: signInDone
    anmeldung --> getrennt: cancelSignIn / signInFailed / expireSignIns (back to statusBefore)
    anmeldung --> verbunden: same, when statusBefore = verbunden
    anmeldung --> abgelaufen: same, when statusBefore = abgelaufen
    anmeldung --> fehler: same, when statusBefore = fehler
    getrennt --> anmeldung: signIn
    verbunden --> anmeldung: signIn
    abgelaufen --> anmeldung: signIn
    fehler --> anmeldung: signIn
    verbunden --> abgelaufen: connectionState
    verbunden --> fehler: connectionState
    verbunden --> getrennt: connectionState, disconnect, remove
    anmeldung --> getrennt: disconnect, remove
    abgelaufen --> getrennt: disconnect, remove
    fehler --> getrennt: disconnect, remove
    getrennt --> [*]: forgotten after remove
    getrennt --> [*]: forceRemove after 7 days, or when frozen
    getrennt --> [*]: connect with the same address, when generation = 0
```

| From | To | By | Condition |
|---|---|---|---|
| — | `anmeldung` | `connect` | |
| `getrennt`, `verbunden`, `abgelaufen`, `fehler` | `anmeldung` | `signIn` | `statusBefore` = the status left |
| `anmeldung` | `verbunden` | `signInDone` | `generation + 1` |
| `anmeldung` | `statusBefore` (default `getrennt`) | `cancelSignIn`, `signInFailed`, `expireSignIns` | |
| `verbunden` | `abgelaufen`, `fehler` | `connectionState` | |
| `verbunden` | `getrennt` | `connectionState` with `trennen` | attaches `ForgetToken` |
| every status | `getrennt` | `disconnect`, `remove` | attaches `ForgetToken`; open sign-ins end as `abgebrochen` |
| `getrennt` with `ForgetToken` | `getrennt` without it, or deleted | `forgotten` | as `then` says |
| `getrennt` with `ForgetToken` | deleted | `forceRemove` | `requestedAt` at least 7 days ago; a frozen connection at once, in any status |
| `getrennt` with `generation = 0`, without `ForgetToken` | deleted | `connect` with the same address | by anyone who may connect |

## State machine of a sign-in

```mermaid
stateDiagram-v2
    [*] --> wartet: connect / signIn
    wartet --> angefordert: signInStart
    angefordert --> code: signInCode
    code --> fertig: signInDone
    wartet --> abgelaufen: signInFailed / expireSignIns
    angefordert --> abgelaufen: signInFailed / expireSignIns
    code --> abgelaufen: signInFailed / expireSignIns
    wartet --> abgelehnt: signInFailed
    angefordert --> abgelehnt: signInFailed
    code --> abgelehnt: signInFailed
    wartet --> abgebrochen: cancelSignIn / disconnect / remove
    angefordert --> abgebrochen: cancelSignIn / disconnect / remove
    code --> abgebrochen: cancelSignIn / disconnect / remove
    fertig --> [*]
    abgelaufen --> [*]
    abgelehnt --> [*]
    abgebrochen --> [*]
```

| From | To | By | `result` |
|---|---|---|---|
| — | `wartet` | `connect`, `signIn` | |
| `wartet` | `angefordert` | `signInStart` | |
| `angefordert` | `code` | `signInCode` | |
| `code` | `fertig` | `signInDone` (in time) | |
| open | `abgelaufen` | `signInFailed` | from the drone |
| open | `abgelaufen` | `expireSignIns` | `time/pz.code_expired` |
| open | `abgelehnt` | `signInFailed` | from the drone |
| open | `abgebrochen` | `cancelSignIn` | `user/pz.cancelled` |
| open | `abgebrochen` | `disconnect` | `user/pz.disconnected` |
| open | `abgebrochen` | `remove` | `user/pz.removed` |

`userCode` is cleared in every transition to a closed status. Sign-ins are deleted together with
their connection, or by [`deleteEndedSignIns`](#schedule-deleteendedsignins) 30 days after
`requestedAt`.

## Error codes of the module

| Code | Status | Operations |
|---|---|---|
| `pz.bad_params` | 422 | all with parameters |
| `pz.bad_address` | 422 | `connect` |
| `pz.not_found` | 404 | all that take an id; `forceRemove` for non-administrators |
| `pz.person_required` | 403 | operations for people |
| `pz.not_set_up` | 409 | all that read the settings or the module room |
| `pz.not_allowed` | 403 | `connect`; `signIn`, `pauseFetching`, `resumeFetching`, `disconnect` and `remove` for who reads the connection but may not write it, also because its room is closed |
| `pz.bad_room` | 422 | `connect` |
| `pz.too_many_signins` | 409 | `connect`, `signIn` |
| `pz.no_drone` | 409 | `connect`, `signIn` |
| `pz.mailbox_connected` | 409 | `connect` |
| `pz.broken_space` | 409 | `connect`, `signIn` |
| `pz.sign_in_running` | 409 | `signIn` |
| `pz.busy` | 409 | `connect`, `signIn`, `remove`, `forceRemove`, `pauseFetching`, `resumeFetching`; also when two calls at once make the own room of a person or connect the same mailbox, or replace the same connection that never got connected; `cause` in the params then says what the kernel answered |
| `pz.not_stuck` | 409 | `forceRemove` |
| `pz.token_not_dropped` | 409 | hook `checkWrite` ("discard" in the failure list) |
| `pz.still_watched` | 409 | hook `checkWrite` ("discard" in the failure list) |
| `pz.admin_required` | 403 | `setDrone` |
| `pz.not_a_drone` | 422 | `setDrone` |
| `pz.not_the_drone` | 403 | drone operations |
| `pz.wrong_state` | 409 | `signInStart`, `signInCode`, `signInDone`, `forgotten` |
| `pz.bad_code_kind` | 422 | `signInCode` |
| `pz.bad_user_code` | 422 | `signInCode` |
| `pz.code_expired` | 422 | `signInCode` |
| `pz.account_mismatch` | 422 | `signInDone` |
| `pz.other_account` | 422 | `signInDone` |
| `pz.mailbox_differs` | 409 | `mailboxCreated` |
| `pz.referenced` | 409 | `remove`, `forceRemove`, `connect` (the connection it would replace) |
| `pz.write_via_operations` | 403 | hook `checkWrite` |
| `pz.system_only` | 403 | `setup`, `expireSignIns`, `deleteEndedSignIns`, `checkTasks` |
| `pz.unknown_operation` | 422 | any unknown name |
