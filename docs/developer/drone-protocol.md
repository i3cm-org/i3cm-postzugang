# Drone protocol

The drone `i3cm-postzugang` has three interfaces: to the kernel and the module `postzugang`, to the
module `mail`, and to its two tools. This page describes what goes over each of them. Containers,
networks, environment variables and the full list of error codes are in the
[operator guide](../operator/README.md) and its [configuration page](../operator/configuration.md).

All calls to the kernel use the REST API with `Authorization: Bearer <token of the drone account>`
(`PZ_KERN`, `PZ_KERN_TOKEN_FILE`). The drone follows no redirects, neither from the kernel nor from
the runners. Errors of the kernel reach the drone's log only as status and `error_id`.

## Endpoints the drone uses

| Endpoint | Purpose |
|---|---|
| `GET /v1/me` | At start: the tenant name (`_tenant.name`), for the notice mail and the log. |
| `GET /v1/objects/{id}` | Read a connection, sign-in or mailbox. `404` counts as "missing or not readable". |
| `GET /v1/types/{type}/objects?where=…&limit=…&after=…` | Lists of ids: open sign-ins, connections to forget, all connections, mailboxes without drafts folder. |
| `POST /v1/modules/postzugang/ops/{op}` | Reports to the module. |
| `POST /v1/modules/mail/ops/{op}` | Calls to `mail`. Deposit calls carry the header `I3cm-Lock`. |
| `GET /v1/drones/me` | The profiles of the account and `config.paused`, before the first cycle and every minute. |
| `POST /v1/upload-tokens` | A token for uploads and the upload address. Of the address only the path is used; the host stays `PZ_KERN`. |
| `POST /upload/{tenant}?single=1` | Upload of a fetched message, with `Authorization: Upload <token>`; answers a ticket. |
| `POST /upload/{tenant}/sessions`, `PUT …/{id}/parts/{n}`, `POST …/{id}/complete`, `DELETE …/{id}` | The same in parts, for a message over 16 MiB. |
| `POST /v1/tickets/release` | Gives up a ticket that no import took. |
| `POST /v1/locks`, `DELETE /v1/locks/{id}` | Lock on one deposit order. |

## The cycle

At start the drone runs `startup` once:

1. If the runner of `work` is busy (a run of an earlier process), it reads the addresses from the
   token file there and retrieves renewed tokens into its store.
2. It stops `work` and `signin`.
3. It lists sign-ins with `status in ('angefordert', 'code') and _frozen = false` (at most 50) and ends each with
   `signInFailed {status: "abgelaufen", error: {class: "drone", code: "pz.drone_restarted"}}`.

Before the first cycle and then every minute it checks its profiles (`postzugang:signer`,
`mail:fetcher`, and `mail-imap-proposal:depositor` unless `PZ_DEPOSIT=off`). If one is missing, it does
only step 1, and not even that without `signer`; see the
[operator guide](../operator/README.md#the-check-of-the-profiles). It checks again after 1, 2, 5 and
then every 10 minutes. With `config.paused: true` (kernel 0.13) it leaves out the deposits and the
fetching; every other step goes on.

Then it repeats a cycle every `PZ_POLL` seconds (default 15):

| Step | What happens | Calls |
|---|---|---|
| 1. Forget | Connections with `ForgetToken`: drop entries, prove the token is out of `work`, report. | `list @postzugang:tokensToForget`, `POST /v1/locks`, `forgotten`, `POST /v1/objects/{id}/fail` |
| 2. Start a sign-in | If no sign-in runs, take one waiting sign-in and run it in its own thread. | `list status = 'wartet' and _frozen = false`, then the [sign-in flow](#sign-in-by-device-code) |
| 3. Deposit | Find drafts folders, then work one deposit order. | [Deposit](#deposit-orders) |
| 4. Mailboxes | Confirmed entries without mailbox: have `mail` create it. | `makeMailbox`, `mailboxCreated` |
| 5. Fetch | A slice of at most 30 seconds across all connections. One with `fetchPausedAt` is left out and looked at again after a minute, without a report. During a slice the drone asks every 5 seconds whether somebody paused the connection, and ends it then; an error that comes up at that moment is not reported. | `mail:import`, `importState` |
| 6. Sign of life | About once an hour, and as soon as a connection recovers after a reported error: first a call without connections, then those with a successful fetch since the last word. If the kernel refuses a call (4xx), each connection of it is named alone. A refused message is no trouble here. A slice that ended before it had looked through a folder or handled a message says nothing. While paused, every connection counts as in order. After an error it waits 5 minutes. | `alive` |
| 7. Housekeeping | Retrieve renewed tokens every 30 minutes; stop `work` when idle (`PZ_IDLE_MINUTES`, default 20); inject collected entries at most every 5 minutes; stop orphaned runs in both tools. | runner only |
| 8. Reconcile | At the first cycle and then hourly. | [Reconciliation](#reconciliation) |

A panic in a cycle ends only that cycle. On `SIGTERM` or `SIGINT` the drone retrieves the tokens
from `work`, stops both tools and exits.

The lock of the tenant is a mutex in the drone, held by whoever injects, retrieves, stops, deposits
or reconciles. It is not in the kernel; therefore only one drone may run per tenant. A lock file
next to the store keeps a second process off the same store.

## Interface to the module

### Sign-in by device code

One sign-in runs at a time. The drone takes one sign-in with `status = 'wartet'` that is not frozen (not necessarily
the oldest).

```mermaid
sequenceDiagram
    participant P as Person
    participant M as Module postzugang
    participant D as Drone
    participant S as Tool signin (DavMail)
    participant W as Tool work (DavMail)
    P->>M: connect / signIn
    M-->>M: sign-in wartet, connection anmeldung
    D->>M: signInStart {id}
    M-->>D: connection, address, generation, owner, login, name, roomName
    D->>S: POST /run (script: device code for exactly this address)
    D->>S: IMAP LOGIN address (blocks)
    S-->>D: log: code and validity
    D->>M: signInCode {id, codeKind, userCode, expiresAt}
    P->>P: enters the code at Microsoft
    S-->>D: LOGIN OK
    D->>S: GET /file token file and log (claims)
    D->>S: POST /remove (stop, wipe)
    D->>D: check claims, store entry
    D->>W: restart with the new entry
    D->>W: IMAP APPEND notice mail to INBOX
    D->>M: signInDone {id, msTenant, oid, account}
    M-->>D: generation
```

Step by step:

1. **`signInStart {id}`.** The answer gives `connection`, `address`, `generation` (before this
   sign-in), `owner`, `login`, `name`, `roomName`. The drone refuses to go on (`signInFailed`) if
   `owner` or `generation` is missing, if `address` does not match its own pattern (`a-z`, `0-9`,
   `.`, `_`, `+`, `-` before the `@`; `a-z`, `0-9`, `.`, `-` after it, with a dot), or if another
   connection already has an entry for the same address in the store.
2. **Password.** The IMAP password for this connection and the new generation is
   `HMAC-SHA256(imap key, connection id ‖ 0x00 ‖ generation + 1)` as hex. The `imap` key is random
   and lies encrypted in the store. DavMail encrypts the refresh token with this password.
3. **Start DavMail in `signin`.** The script writes the DavMail settings (mode `O365Graph`,
   authentication `O365DeviceCode`, tenant `organizations`, user whitelist = exactly the address,
   scope `openid profile offline_access Mail.ReadWrite`, IMAP on port 1143) and a log setting with
   DEBUG only for the logger `O365Token`. The drone waits up to 120 seconds for an IMAP greeting.
   Meanwhile it checks about every 5 seconds whether the sign-in was cancelled.
4. **Report the code.** A watcher reads the DavMail log every 2 seconds. It accepts a prompt only
   with one of the links `https://microsoft.com/devicelogin`, `https://login.microsoft.com/device`,
   `https://www.microsoft.com/link`. It reports `signInCode {id, codeKind: "ms-devicelogin",
   userCode, expiresAt}` with `expiresAt` = now plus the validity from the log, at most 900
   seconds. A failed report is repeated up to 5 times. A second, different code in the same run
   aborts the sign-in (`drone/pz.second_code`). If the sign-in in the kernel is no longer
   `angefordert` or `code`, the watcher stops DavMail (`time/pz.code_expired` for `abgelaufen`,
   otherwise `user/pz.cancelled`). The watcher gives up after 20 minutes, or after 2 minutes in
   which the kernel was not readable (`kernel/pz.kernel`).
5. **LOGIN.** `LOGIN <address> <password>` blocks until the person has entered the code and
   consented. If it fails after the code ran out: `time/pz.code_expired`; otherwise
   `auth/pz.signin_failed`.
6. **Check.** From the log: exactly one `Token:` line of `davmail.exchange.auth.O365Token`, with
   the account name (`unique_name`, else `preferred_username`), `tid` and `oid`. From the token
   file: exactly one entry, under the address. The drone then stops `signin` (the token file and
   the log are deleted). It refuses personal Microsoft accounts, an account name other than the
   address (`target/pz.upn_differs`), an invalid `tid`, and granted scopes beyond the requested
   ones plus `email` or containing `.Shared`.
7. **Store and inject.** The entry (connection, generation, address, `oid`, `tid`, the encrypted
   token, unconfirmed) goes into the store; the mailbox of an earlier entry of the same connection
   is kept. The drone restarts `work` at once with the new entry.
8. **Notice mail.** The drone logs in to `work` as the address and appends a fixed notice to
   `INBOX`: tenant, room, requesting person and login, and the link to revoke the app at
   Microsoft. Up to three tries, 5 seconds apart. Without the notice mail the sign-in fails
   (`notice/pz.notice_failed` or `notice/pz.notice_login`) and the entry is undone.
9. **`signInDone {id, msTenant, oid, account}`.** `account` is the address. If the call fails, the
   drone looks at the connection up to three times, 5 seconds apart: `verbunden` with the new
   generation counts as accepted; still `anmeldung` sends `signInDone` again; anything else gives
   up. Accepted: the entry is marked confirmed. Refused: the entry is undone
   (`kernel/pz.done_refused`); the drone does not pass on the module's code.

Undoing an entry: at a repeated sign-in the previous entry of the connection is restored; at a
first sign-in the entry is removed.

Every error ends with `signInFailed {id, status, error: {class, code}}`: `status` is `abgelaufen`
for `pz.code_expired`, otherwise `abgelehnt`. A panic in the thread reports `drone/pz.panic`. The
`signin` tool is stopped at the end in every case.

### Reports about tokens

When a login to `work` fails, the drone reads the DavMail log since the attempt:

| Log shows | Report | Effect |
|---|---|---|
| `invalid_grant` | `connectionState {status: "abgelaufen", error: {class: "auth", code: "invalid_grant"}}` | Connection `abgelaufen` |
| `refresh token failed` without a network cause, the third time in a row | `connectionState {status: "fehler", error: {class: "auth", code: "pz.refresh_failed"}}` | Connection `fehler`; next try at the earliest 5 minutes after a failure |
| `No valid refresh token found` | none | The entry is injected again |
| nothing, or a network cause (time-outs, refused or reset connections, TLS errors, 502, 503, 504) | none | Status stays |

The drone never calls `connectionState` without `status`; `checkedAt` therefore shows the last
sign-in.

### Forgetting

The drone lists `@postzugang:tokensToForget`. If there is work, it takes a lock by this filter (at most
50 connections per cycle, 10 minutes). The kernel gives a paused drone no lock by filter; during a pause
it therefore locks the listed connections by id and keeps the waiting time after a failed attempt itself
(60 s, doubled, at most 1 hour). Such a lock also takes connections with an open failure, so during a
pause it tries those once an hour. For the connections it gets:

1. If one of them has an entry and `work` runs, the drone retrieves renewed tokens and stops
   `work`. If retrieving fails, it waits for the next cycle; after three failed cycles it stops
   `work` anyway.
2. It removes the entries from the store and saves it.
3. It reads the token file in `work`. A connection whose address is still there
   has failed; the others go on.
4. It calls `forgotten {id}` for each connection, with the lock. If the answer says `deleted`, it also
   deletes the fetch progress of the connection.

For every connection not reported as `forgotten` it reports a failed attempt with
`POST /v1/objects/{id}/fail`: the step in `message`, details in `log`, never the address or the
token. The kernel then leaves the connection out of the lock for a while, and after the twentieth
attempt until an administrator retries it. The drone always releases the lock at the end; a lock that
expires counts as a failed attempt.

### Reconciliation

At the first cycle and then hourly, the drone compares its store with the kernel:

1. It lists all connections (`generation >= 0`, at most 20,000) and reads each. If the kernel
   lists none while the store has entries, it aborts and deletes nothing.
2. It deletes the fetch progress of connections that no longer exist.
3. For each entry:

| Kernel shows | Effect on the entry |
|---|---|
| A higher `generation`, or another `address` | Removed (outdated). |
| Same generation and `verbunden`, entry unconfirmed | Confirmed. |
| Entry unconfirmed and older than 1 hour | Removed. |
| Connection not in the list, entry younger than 1 hour | Kept. |
| Connection not in the list but readable on its own | Kept. |
| Connection gone (`404`) | Marked; removed after 24 hours missing. |

4. Every connection in `verbunden` without an entry of the same generation gets
   `connectionState {status: "abgelaufen", error: {class: "drone", code: "pz.no_entry"}}`.

If reconciliation fails, it is retried in the next cycle.

## Interface to `mail`

The drone account carries the profiles of `mail` for importing and depositing (see the
[tenant administrator guide](../tenant-admin/README.md#setup)). The drone never decides who may
read or confirm; `mail` does, by the rights of the room.

### Mailbox of a connection

For every confirmed entry without mailbox, at most once per hour per connection:

1. `POST /v1/modules/postzugang/ops/makeMailbox {"id": "<connection id>"}`; the module asks `mail`.
   A module before 0.14.1 answers `module.unknown_operation`; the drone then calls
   `createConnectionMailbox {"connection": "<id>"}` at `mail` itself. The answer carries
   `mailbox` (directly or under `result`): 1 to 64 characters `A-Z`, `a-z`, `0-9`, `-`, `_`.
   On `version.changed` the drone calls again at once, up to twice.
2. The drone stores the id in the entry. From then on it fetches only into this mailbox and
   deposits only there.
3. `mailboxCreated {id, mailbox}` records it at the connection. If the connection shows no mailbox
   later, the drone reports it again; if it shows another one, fetching stops with
   `import/pz.mailbox_differs`.

### Fetching

A pass reads the folders of the mailbox over IMAP in `work`, read-only, and hands each message to
`mail`.

Preconditions per connection: the entry is confirmed and has a mailbox; the connection is
`verbunden` with the entry's generation; `importSince` is a valid time (otherwise `importState
fehler` with `pz.no_import_since`).

Folders: all except those marked `\Noselect`, `\NonExistent`, `\Trash`, `\Junk`, `\Drafts`, those
whose name or a part of it is trash, junk, spam, deleted items, drafts or outbox (English and
German names), and everything below a folder marked `\Trash`, `\Junk` or `\Drafts`. Folder names
are decoded from modified UTF-7; the hierarchy delimiter becomes `/`.

Per folder: `EXAMINE`, then `UID SEARCH SINCE <date of importSince> UID <next>:*`, sizes with `UID
FETCH (UID RFC822.SIZE)` in chunks of 50, then each message with `UID FETCH (UID INTERNALDATE
FLAGS BODY.PEEK[])`. New UIDs come first, then due retries.

Per message:

1. `POST /upload/{tenant}?single=1&mediaType=message/rfc822&sha256=<hex>` with the raw bytes. The
   upload token is renewed after 30 minutes and once when the kernel refuses it. The drone keeps the
   last ticket: if the answer to the import got lost, the repetition sends the same ticket and so the
   same body.
2. `POST /v1/modules/mail/ops/import`, `Idempotency-Key: <key>`:

```json
{"mailbox": "<mail:Mailbox id>", "ticket": "<ticket>", "folder": "INBOX/Projects", "flags": ["\\Seen"], "receivedAt": "2026-12-04T10:22:05+01:00", "origin": "imap"}
```

| Field | Content |
|---|---|
| `mailbox` | The mailbox of the entry. |
| `ticket` | Ticket of the upload. |
| `folder` | Decoded folder name with `/`. |
| `flags` | The message's flags, without `\Recent`, only names of letters, digits and `\ $ _ - .`, at most 64 characters. |
| `receivedAt` | INTERNALDATE as RFC 3339, if readable. |
| `origin` | Always `imap`. |

The key is the first 16 bytes, as hex, of
`SHA-256("pz-import" \0 "v1" \0 connection \0 mailbox \0 folder \0 UIDVALIDITY \0 UID)`. A retry
of a refused message appends `-r<tries>`: the earlier ticket is given up, and nothing was created on
the failed attempt. On `idempotency.conflict` (the key was used with another ticket: the drone lost its
progress or its ticket) the drone asks once more at once, with the same ticket and the key
`<key>-t<hash of the ticket>`; `mail` then says whether the message is there. If the first import is
still running at that moment, `mail` may store the message twice.

A message over 16 MiB is not held in memory: each 8 MiB read from IMAP go to the kernel as one part of
an upload session, and the session is completed with number of parts and SHA-256 when the answer of
the IMAP server is complete. If anything fails before, the drone gives up the session.

| Answer of `mail` or the kernel | Counted as |
|---|---|
| success with `duplicateOf` set or `duplicate: true`; `mail.duplicate`; `integrity.not_unique` on `contentHash` | duplicate (done) |
| success otherwise, also with `cut: "pending"` | imported |
| on the call `import`: `rights.denied`, `object.not_found`, `mail.not_importer`, `mail.not_a_mailbox`, `mail.cannot_freeze`, `dms.channel_retired`, `room.protected`; on upload or `import`: `401`/`403` without a code or with `auth.*` | stop fetching this connection for 60 minutes |
| `500` on the call `import` three times for the same message, in three cycles | put back (`kernel.failed`): retry every hour for a day, then daily |
| `429`, any other `5xx`, network; `upload.too_many`, `upload.staging_full`, `upload.completing`, `ticket.too_many`, `idempotency.in_progress`; `dms.channel_paused` (never reported as an error) | end the slice, retry in the next cycle |
| any other code, including a refused upload | refused: retry after 1 hour, 4 hours, then daily |

After `mail.duplicate` with `existing` the drone calls `POST /v1/modules/mail/ops/addSource {"mail":
"<existing>", "origin": "imap", "account": "<address of the connection>", "path": "<folder>"}`. From
`mail` 0.22.5 on this writes nothing when the mail came from the same place; an older `mail` notes the
place once more. A failure is logged and not repeated.

Limits: per slice 50 messages, 64 MiB and 30 seconds, across all connections. The limits are
checked before each message, so one large message may exceed them. Five new messages in a row refused with the same code stop fetching for 60
minutes (`pz.import_same_failure`). A message whose fetch breaks the line three times counts as
refused.

The progress per connection (per folder UIDVALIDITY, next UID, retries) lies in a file
`<store>.import/<connection id>.json`, without contents. A changed UIDVALIDITY starts the folder
again; the idempotency keys keep `mail` from creating duplicates.

After each slice the drone reports `importState` (only when it changes), always with class
`import`:

| Result of the slice | `state` | `error.code` | Next slice |
|---|---|---|---|
| Not at the end yet | `läuft` | — | next cycle |
| At the end, nothing open | `fertig` | — | 5 minutes |
| At the end, refused messages open | `fehler` | `pz.import_refused` | 5 minutes |
| A folder could not be opened or searched | `fehler` | `pz.import_folder` | 5 minutes |
| Stopped | `fehler` | the code of `mail` or the kernel, `pz.import_same_failure`, or `pz.import_stopped` | 60 minutes |
| No valid `importSince` | `fehler` | `pz.no_import_since` | 60 minutes |
| Mailbox in the kernel differs from the drone's | `fehler` | `pz.mailbox_differs` | 60 minutes |
| Network or kernel failing, for less than an hour | no report | — | 5 minutes |
| Network or kernel failing for over an hour | `fehler` | `pz.import_infra` | 5 minutes |

### Deposit orders

Each cycle the drone first finds drafts folders, then works one deposit order. With `PZ_DEPOSIT=off` it
does neither. The two lists and the profile come from the way module `mail-imap-proposal`; without it
the drone halts instead of falling back.

**Drafts folder.** For each mailbox in `@mail-imap-proposal:mailboxesWithoutDraftsFolder` (backoff 1, 5, 15,
then 60 minutes per mailbox after a failure), it opens the mailbox like a deposit target (without
an order), takes `draftsFolder` of the mailbox if set, otherwise the one folder marked `\Drafts`,
and reports `POST /v1/modules/mail/ops/draftsFolderFound {"mailbox", "name", "uidValidity"}`.

**Order.**

1. `POST /v1/locks {"filter": "@mail-imap-proposal:readyToDeposit", "limit": 1, "mode": "write", "ttl": 600}`.
   The answer gives `lock` and `objects`.
2. `mail:depositJob {"id"}` with `I3cm-Lock: <lock>`. The order carries `target`, `eml` (base64),
   `fingerprint`, `depositId`, `confirmedBy`, `confirmedAt` and `mailbox`, and `begun` when an earlier
   attempt began to write and did not report.
3. The drone checks the order itself:
   - `fingerprint` = `sha256:` + hex of SHA-256 over the decimal length of the message, `:`, the
     message bytes, and the target as canonical JSON (keys sorted, no whitespace; a target given
     as a string is taken as is);
   - `depositId` has 16 to 64 letters or digits and stands in the header `X-I3cm-Deposit-Id`;
   - `target.folder` is set, `target.uidValidity` is a number;
   - `target.flags` contain `\Draft` and nothing but `\Draft` and `\Seen`.
4. For a target with `access: "davmail"` it checks the connection:
   - the connection is `verbunden`; `target.connection`, `target.generation`, `target.address` (exactly)
     and `target.account` (case ignored) match the connection and the drone's entry;
   - the mailbox of the order (else `target.mailbox`) is the one in the drone's entry;
   - `confirmedBy` is set; `confirmedAt` is at most 7 days old and at most 5 minutes in the future.

   Then it injects the entry into `work` if needed and logs in.
5. The folder must exist and have the frozen UIDVALIDITY. If a message with the same
   `X-I3cm-Deposit-Id` is already there, the order counts as deposited. If it is not there and the
   order carries `begun`, the drone reports `unclear` and writes nothing: the person may have sent or
   moved the draft.
6. While at least half of the lock's time is left, `mail:beginDeposit {"id"}` with `I3cm-Lock`. Without
   an answer that names the beginning (`begun.at`), or with `repeated: true`, the drone writes nothing.
7. The drone appends the message with the target's flags. Without `APPENDUID`, or when the server
   refuses after it took the message, it searches for the header again. When the connection breaks
   after the message went out, it signs in anew and searches. If the message is not there, the drone
   reports `retry` without `written`: the server may still be creating it, and the next attempt only
   searches.
8. `mail:deposited` with `I3cm-Lock`, a final status up to three times while no answer comes, then
   `DELETE /v1/locks/{lock}`.

Report format:

```json
{"id": "<order>", "status": "deposited", "folder": "Drafts", "uidValidity": 7, "uid": 1234}
{"id": "<order>", "status": "retry", "folder": "Drafts", "error": {"class": "pending", "code": "pz.not_yet_injected"}, "retryAfter": 60}
{"id": "<order>", "status": "failed", "folder": "Drafts", "error": {"class": "target", "code": "mail.folder_mismatch"}, "uidValidity": 9}
{"id": "<order>", "status": "retry", "folder": "Drafts", "error": {"class": "server", "code": "pz.over_quota"}, "written": false, "begun": "2026-12-30T14:00:00Z"}
{"id": "<order>", "status": "unclear", "folder": "Drafts", "error": {"class": "server", "code": "pz.begun_not_found"}}
```

| `status` | Fields | Meaning |
|---|---|---|
| `deposited` | `folder`, `uidValidity`, `uid` (if known) | The message is in the folder. |
| `retry` | `folder`, `error {class, code}`, `retryAfter` (seconds, only with `pz.not_yet_injected` and `pz.work_restart`: 60), `written: false` with `begun` (certainly nothing written since `beginDeposit`; `begun` is the `at` of the drone's own beginning) | `mail` submits the order again. It forgets the beginning only with `written: false` and the matching `begun`. |
| `failed` | `folder`, `error {class, code}`, `uidValidity` (only when the folder's UIDVALIDITY differs from the target), `begun` (as with `retry`, after `beginDeposit`) | Final, and nothing was written. With `mail.folder_mismatch` and the seen `uidValidity` (and the folder now found by `\Drafts`), `mail` forgets the folder. |
| `unclear` | `folder`, `error {class, code}`, `uidValidity` (as with `failed`) | The draft may have been written. No further attempt; a person decides. |

Classes: `pending`, `drone`, `auth`, `network`, `kernel`, `server`, `target`, `config`. If the
order is unreadable or the lock too old before `beginDeposit`, the drone reports nothing; the order
stays queued. If the kernel or `mail` refuses the order or its report (a `4xx` other than `429`, such as
`room.protected` while the room of the mailbox is closed), the drone lets this order rest for 1, 5, 15, then
60 minutes and takes the next one. The list still names the resting order, so the drone locks as many orders more
as are resting, at most 100 together (the limit of the kernel; with 100 resting the others can wait), and works the first that is not. It keeps no journal: when the order's turn comes, `begun` tells it to search
and not to write. If the lock is too old after it, the drone reports `retry` with `written: false`. The codes per class are listed in the
[operator guide](../operator/README.md#deposit-report-to-the-mail-module).

A target with another `access` is a test access over plain IMAP: the server must be listed in
`PZ_PLAIN_IMAP`, and the password comes from `PZ_CRED_<REF>` with `_SERVER` and `_ACCOUNT` bound to
the target. It is not meant for operation.

## Interface to the tools

The two tools `signin` and `work` run DavMail in its unchanged image with the i3cm-runner as entry
point. The drone reaches each over HTTP (runner) and IMAP (DavMail):

| Variable | Default | Meaning |
|---|---|---|
| `PZ_SIGNIN_RUNNER`, `PZ_WORK_RUNNER` | — (required) | Base URL of the runner. |
| `PZ_SIGNIN_IMAP`, `PZ_WORK_IMAP` | — (required) | `host:port` of DavMail's IMAP, port 1143. |
| `PZ_WORKDIR` | `/work/pz` | Working directory in the tool (tmpfs). |
| `PZ_DAVMAIL` | `/davmail/entrypoint.sh` | Start command of DavMail in the image. |

### Runner HTTP

| Endpoint | Body or query | Answer | Use |
|---|---|---|---|
| `POST /run` | `{"cmd": "/bin/sh", "args": ["-c", script], "cwd": workdir, "env": {"HOME": workdir}, "timeout_s": 86400, "max_output": 1024, "list_files": false}` | `{"exit_code", "error"?}` when the task ends; `409` when busy | Start DavMail under a wrapper. Blocks until the wrapper ends. |
| `GET /health` | — | `{"busy": bool}` | Is a task running? Unreadable counts as busy. |
| `POST /remove` | `{"path": "<workdir>/run"}` or `{"path": "<workdir>"}` | — | Stop DavMail (the wrapper sees `run` gone), then wipe the working directory. |
| `GET /file?path=<workdir>/<name>` | — | file bytes; `404` when missing | Read `oauth.properties` (token file), `stdout.log` or `davmail.log`. At most 4 MiB; a larger file is an error. |

The runner runs one task at a time and has no cancel endpoint. The script:

1. writes `davmail.properties`, `log4j.properties` and `oauth.properties` to the working directory
   with quoted here-documents, under `umask 077`;
2. creates the file `run`;
3. replaces itself with a fixed loop that starts DavMail and waits while `run` exists and DavMail
   lives; on exit it kills DavMail and deletes the token file, `run` and the logs.

After step 3 no token stands in the process arguments. Only values that pass a fixed pattern go
into the script: the address, the directory (`organizations` or a GUID), `{AES}` values of the
token file, the working directory, the start command and the heap size. The JVM gets `-Xmx256m`
in `signin` and `-Xmx512m` in `work`.

`work` runs with the stored-token authenticator, tenant `organizations` and all usable entries
(confirmed, or created less than an hour ago) in one token file. Renewed tokens are retrieved by
reading the token file twice, a second apart. The drone takes the file only if both reads agree,
and from it only the lines of injected addresses that match the pattern; for a missing line the
store keeps the old value.

### IMAP to DavMail

Plain IMAP inside the tenant network, port 1143. Each connection logs in with its address and its
own password (see the [sign-in flow](#sign-in-by-device-code)).

| Command | Use |
|---|---|
| `LOGIN` | In `signin`: blocks during the device code flow. In `work`: per connection. |
| `LIST` | Folders for fetching and for finding the drafts folder. |
| `EXAMINE` | Open a folder read-only, read UIDVALIDITY. |
| `UID SEARCH SINCE … UID n:*` | New messages. |
| `UID SEARCH HEADER X-I3cm-Deposit-Id …` | Was a deposit already made? |
| `UID FETCH (UID RFC822.SIZE)` | Sizes. |
| `UID FETCH (UID INTERNALDATE FLAGS BODY.PEEK[])` | Fetch a message without setting `\Seen`. |
| `APPEND` | Only the notice mail into `INBOX` and confirmed drafts. |
| `LOGOUT` | End of a session. |

The drone never sets flags, moves or deletes messages.

## Security model in brief

- **Tokens only at the drone.** The store is encrypted with AES-256-GCM under a key derived by
  HKDF-SHA256 from a secret only the drone reads (`PZ_SECRET_FILE`). The refresh tokens in it are
  in addition encrypted by DavMail with the per-connection IMAP password. No token, password or key
  goes to the kernel, into an object, a report or the log.
- **In the tools** tokens exist only in memory and on the tmpfs while DavMail runs.
- **The runner has no authentication.** Its protection is the network: one network per tenant, no
  published port, no route from the host, the tools reach only the Microsoft sign-in and Graph
  names. See [Networks](../operator/README.md#networks).
- **Drone to kernel** runs over HTTP without TLS in this version; keep that path on an internal
  network.
- **The module trusts the named drone account.** Whoever holds its token can send reports to the
  module and act on `mail` with its profiles, but obtains no token for a mailbox. Residual risks are
  in the [tenant administrator guide](../tenant-admin/README.md#residual-risks).
- **The drone checks deposits itself**, with data from the kernel: the binding to the mailbox is in
  its own store.

## Older mode

`PZ_MODE=lan` starts an older single-mailbox mode with a local page. It is still in the program
and does not belong in operation. The feature `testkit` adds a test kit for tests without
Microsoft; it is not a default.
