# Postzugang for operators

| Page | Content |
|---|---|
| this page | containers, networks, secret, store, backup, fetching, shutdown, logs, error codes |
| [configuration.md](configuration.md) | variables of the stack and of the drone |

This document describes how to operate the drone `i3cm-postzugang` (version 0.8.1) with its two tools, matching the module `postzugang` 0.14.1.

The drone writes its log lines and start messages in German. This document quotes them literally and adds the meaning in parentheses.

## Terms

- **Drone:** a separate program next to the kernel. It talks to the kernel through an account of its own (the drone account).
- **Tool:** a container that the drone uses for a task. The i3cm-runner runs in it, a small service that executes orders of the drone.
- **Wrapper:** the script under which DavMail runs in the tool. It ends DavMail on instruction of the drone and then deletes the token file.
- **Store:** the encrypted file of the drone with the tokens.
- **Entry:** the record of a connection in the store.
- **Progress:** the file per connection in which the drone records how far it has fetched mails.
- **Slice:** the part of a cycle in which the drone fetches mails. At most 30 seconds.

## Commissioning

1. **Create the networks.** A separate network for the tenant and the path of the drone to the kernel (see [Networks](#networks)).
2. **Generate the secret** (see [The secret](#the-secret)).
3. **Store the token of the drone account.** The tenant administrators create the drone account and give you the token. The account carries the profiles `postzugang:signer`, `mail:fetcher` and `mail-imap-proposal:depositor`, each without a room; the last one is not needed with `PZ_DEPOSIT=off`. Store the token as a file that only the drone reads.
4. **Set the variables** (see [Environment variables](configuration.md#environment-variables-of-the-drone)).
5. **Start the tools,** then the drone. The program of the drone is built without the test kit.
6. **Check the start line.** It names the version and the name of the tenant. It does not contain "TESTBAUSATZ" (test kit).
7. **Check the network.** From the host, no runner and no IMAP port answers.
8. **Name the drone.** The administrators call `setDrone` (see [tenant administrator guide](../tenant-admin/README.md)).
9. **Trial.** A person connects a mailbox in a room and finds the notice mail. The connection receives a mailbox at `mail` (field `mailbox`), and `importState` becomes `läuft` or `fertig`. Check with an unread test mail that it stays unread after fetching. After that the person disconnects again.

## The four containers per tenant

Every i3cm tenant gets its own set of four containers. Tenants share nothing.

| Container | Content | Runs |
|---|---|---|
| Drone | The program `i3cm-postzugang`. Holds the secret and the store of the tokens. | permanently |
| `signin` | DavMail in the unchanged image, i3cm-runner as entry point. Sign-in by device code. | DavMail only during a sign-in |
| `work` | DavMail in the unchanged image, i3cm-runner as entry point. Fetching and depositing with stored tokens. | DavMail while a connection is being fetched; otherwise on demand, ends when idle |
| `ausgang` | nginx as the only way out of the tools: passes TLS only to `login.microsoftonline.com` and `graph.microsoft.com`, recognised by the server name (SNI), without breaking it open. Closes and logs everything else. | permanently |

The drone controls the tools through the HTTP interface of the runner (`/run`, `/health`, `/remove`, `/file`). It talks to DavMail over IMAP on port 1143. The drone sets the port and it is fixed.

### Requirements for the tools

- **No volume for data.** Only the runner is mounted, read-only. Everything else is on a tmpfs (`/work`, 64 MiB, mode 711).
- **User.** The runner runs as `root` in the tool and switches to a separate user ID per task. Do not set another user for the tools.
- **Memory limit.** `signin` 512 MiB, `work` 768 MiB. The drone starts the JVM with `-Xmx256m` and `-Xmx512m` respectively.
- **Directory at Microsoft.** `signin` and `work` run through the common endpoint `organizations`. Microsoft finds the directory of every account itself; accounts from several directories are meant to run in the same `work` (not yet proven with two directories).
- **Privileges.** Drop all capabilities. The runner needs only `SETUID`, `SETGID`, `CHOWN`, `FOWNER`, `DAC_OVERRIDE` and `KILL`, to switch the user ID per task and to clean up. In addition `no-new-privileges`.
- **No lasting state.** The tools keep nothing across a restart. After a restart of a tool the drone injects the tokens again with the next order.
- **Pin the image.** Give the DavMail image with its digest.
- **Runner spool** on the tmpfs (`I3CM_RUNNER_SPOOL=/work/spool`).

### Requirements for the drone

- One volume for the store (default `/data`). The fetch progress is in it too.
- The secret and the token of the drone account as files, readable only by the drone.
- Exactly one process per store (see [The store](#the-store)).

## Networks

The runner accepts every order without authentication. Whoever reaches it can execute commands in the tool and read the token file. The protection lies in the network alone.

- **A separate network per tenant.** Only the four containers of the tenant are in it. The drone is additionally attached to the internal network in which it reaches the kernel. The tools are not attached there.
- **IMAP, too, only for the drone.** In both tools DavMail accepts IMAP connections from the whole network. Every connection has a password of its own, but the port is open. Nobody except the drone may reach it.
- **No published port.** Neither runner nor IMAP are reachable from outside.
- **The runner must not be reachable from the host.** The drone therefore runs as a container in the network of the tenant, not as a process on the host. After the setup, check from the host that no runner answers.
- **Tools without incoming connections from outside, outgoing only to Microsoft.** DavMail needs the sign-in and Graph endpoints of Microsoft over HTTPS. From 0.7.1 on the drone switches off DavMail's check for new versions; before, DavMail asked `davmail.sourceforge.net` at every start. Block everything else. In the stack under `deploy/mandant` the tools sit in an internal network without a route outside; the two Microsoft names point to `ausgang` (`extra_hosts`), which alone is also attached to an outside network.
- **Drone to kernel.** The drone talks to the kernel over HTTP. TLS is not built into this version. Route this path only over an internal network. The token of the drone account, the messages to be deposited and all fetched mails travel over it.
- **The drone needs no internet.** It talks only to the kernel and the two tools.

The drone follows no redirects from runner and kernel.

## Configuration

The variables of the stack and the environment variables of the drone are in [configuration.md](configuration.md).

## The secret

From the secret the drone derives the key with which it encrypts the store (HKDF-SHA256, then AES-256-GCM).

### Generating

Generate the secret from `/dev/urandom`, at least 32 bytes, a separate one per tenant:

```
umask 077
head -c 48 /dev/urandom > secret
```

The drone checks only the length. It accepts a secret made of a word or of identical characters, but such a secret protects nothing. Use only random data.

Only the drone may read the file. The secret does not belong in the stack description, in environment variables or in a repository.

### Rotating

1. Generate a new secret.
2. Set `PZ_SECRET_FILE` to the new and `PZ_SECRET_OLD_FILE` to the old secret.
3. Restart the drone. It opens the store with the old secret and immediately writes it with the new one.
4. Remove `PZ_SECRET_OLD_FILE` and delete the old secret. Restart the drone.

The people notice nothing of this. The key for the IMAP passwords is in the store and does not change on rotation.

If neither secret fits, the drone does not start. It does not overwrite the store in that case.

### After a leak

- **Only the secret leaked:** Rotate it. Without the store the old secret is of no use.
- **Secret and store leaked together:** All tokens count as known. Stop the drone. Delete the store. Generate a new secret. Start with `PZ_STORE_NEW=1`. The drone then sets all connections to `abgelaufen`, and all people sign in again. In addition, have the people revoke at Microsoft: the old tokens stay valid there until they are revoked or expire.

## The store

The store is a file in the volume of the drone. It is the only permanent place for tokens.

### Content

- One entry per connection: ID of the connection, sign-in counter, address, identifier of the Microsoft account, ID of the directory, who created the connection according to the kernel, the ID of the mailbox at `mail` and the token.
- At most one entry per address. A new entry replaces only that of the same connection. If another connection already carries the address, the drone refuses the sign-in and leaves the existing entry untouched.
- The token is stored as DavMail writes it: encrypted by DavMail with the IMAP password of the connection.
- The key for the IMAP passwords. The drone generates it randomly when it creates the store. It is not derived from the secret.

The drone computes the IMAP password of a connection from this key, the ID of the connection and the sign-in counter. It is a different one after every new sign-in. It is in no file, in no log and in no order to the kernel.

The whole file is encrypted with AES-256-GCM. So whoever wants a token in plain text needs secret and store.

### Files

| File | Purpose |
|---|---|
| `<store>` | The encrypted store, mode 600. |
| `<store>.neu` | Intermediate file when writing. The drone writes, syncs and renames. |
| `<store>.lock` | Lock file. The drone holds an exclusive lock on it while it runs. |
| `<store>.angelegt` | Marker: there already was a store here. |
| `<store>.import/<connection>.json` | Fetch progress per connection, mode 600, unencrypted. See [Fetching mails](#fetching-mails). |

**The lock.** A second process on the same store exits with "Ablage wird von einem anderen Prozess benutzt" (store is in use by another process). This prevents an old process from writing back a token that was already deleted. When replacing the container, the old process must have ended before the new one starts. The lock holds only on the same host; do not put the store on a network drive that does not reliably support file locks.

**The marker.** If the store is missing although the marker is there, the drone does not start: "Ablage fehlt, obwohl sie angelegt war" (store is missing although it had been created). This protects against a lost or wrongly mounted volume. Otherwise the first reconciliation would set all connections to `abgelaufen`. Check the volume first. Only if the store is really lost, start once with `PZ_STORE_NEW=1`.

Do not delete the marker and the lock file by hand.

## Backup

- **Do not back up the store.** Exclude the volume of the drone from backups and snapshots. Access to third-party systems does not belong in a backup.
- **Do not copy tokens anywhere.** Not the store, not the token file from a tool, not the memory of a tool.
- **Never back up secret and store together.** Whoever has both has the tokens.
- **Loss of the store is no data loss.** The people sign in again. Nothing more is lost.
- **Loss of the progress is no data loss.** The drone then looks at all mails from `importSince` on again. `mail` rejects the ones already fetched as duplicates. This costs time and load, nothing else.

### After a restore of the kernel

The reconciliation brings kernel and store together:

- Connections that show `verbunden` but have no matching entry become `abgelaufen` (code `pz.no_entry`).
- The drone removes entries whose connection has a higher counter or another address in the kernel.
- The drone removes entries whose connection is missing in the kernel only when it is missing twice at an interval of at least 24 hours.
- The drone removes entries that are older than one hour and whose sign-in the kernel never confirmed.
- Entries younger than one hour never count as missing.
- If the kernel reports no connections at all although entries exist, the reconciliation aborts and deletes nothing.

## The check of the profiles

Before the first cycle and then every minute the drone asks the kernel which profiles its account holds and whether it is paused (`GET /v1/drones/me`). While a profile is missing it asks after 1, 2, 5 and then every 10 minutes. A missing profile would otherwise go unnoticed: the drone would simply find nothing to do.

| Line in the log | What it means | What to do |
|---|---|---|
| `all profiles are there, working` | The check passed for the first time, or again after a halt. | – |
| `halted: pz.profile_missing: …` | The account lacks the named profiles. The drone signs in, fetches and deposits nothing. As long as it still holds `postzugang:signer`, it goes on dropping the tokens of connections that end. | The tenant administrators assign the profile without a room. The drone goes on without a restart, after 10 minutes at most. |
| `paused: …` | The tenant administrators paused the drone (from kernel 0.13). It fetches and deposits nothing. Sign-ins, new mailboxes and the dropping of tokens go on. | – |
| `halted: pz.auth: …` | The kernel refuses the token of the drone. | Store a new token and restart the drone. |
| `halted: pz.check_failed: …` | The account is not a drone account, or the kernel does not name its profiles. | Check the account and the version of the kernel (0.12.8 or later). |
| `check of the profiles: …` | The kernel did not answer. What held before goes on. | – |

When it halts, the drone retrieves the tokens from `work` and stops the tools. The process keeps running, so the state is visible in the log and not in a restart loop. The check sees the names of the profiles, not the rooms at which they are assigned.

## What the drone does regularly

| Activity | Interval |
|---|---|
| Cycle: disconnect, start the next sign-in, find the drafts folder, write deposits, have mailboxes created at `mail`, fetch mails, maintain the tools | every `PZ_POLL` seconds |
| Fetch mails | per cycle one slice of at most 30 seconds across all connections |
| Have the mailbox created at `mail` after a failure | hourly per connection |
| Retrieve renewed tokens from `work` | every 30 minutes, before every stop, at start, on shutdown |
| Inject new entries into `work` (restart of DavMail) | collected, at most every 5 minutes. Exception: a successful sign-in injects its entry immediately and restarts `work` for it |
| Write deposits | at most one order per cycle, so 4 per minute with the default |
| Find the drafts folder again after a failure | after 1, 5, 15, then every 60 minutes per mailbox |
| End `work` when idle | after `PZ_IDLE_MINUTES` |
| Reconciliation with the kernel | at start and hourly |

In addition:

- **Lock of the tenant.** Injecting, retrieving, stopping, depositing and reconciliation run one after another. The lock is in the drone itself, not in the kernel. Therefore only one drone may run per tenant. Two things secure this: the lock file at the store and the drone account named in the settings of the module.
- **Sign-ins run one after another.** A sign-in runs in a thread of its own and waits up to 20 minutes for the person.
- **A sign-in restarts `work`.** The new entry is injected immediately so that the drone can write the notice mail. This briefly interrupts fetching and deposits of other connections; they are retried. The sign-in waits for the end of a running slice for this.
- **The notice mail is mandatory.** The drone tries the deposit up to three times at intervals of 5 seconds. If it fails at the first sign-in, the drone removes the entry. If it fails at a repeated sign-in, the drone restores the previous entry.
- **Check before Microsoft.** If another connection already has an entry for the same address, the drone ends the sign-in before DavMail starts (`target/pz.mailbox_connected`). The reconciliation clears outdated entries.
- **`PZ_POLL` limits the throughput.** Per cycle the drone takes one deposit order. A shorter interval raises the throughput and the load on the kernel.
- **Orphaned runs.** In every cycle the drone asks both runners. If something runs in `work` that it does not manage, it retrieves the tokens and stops it. If something runs in `signin` without a sign-in, it stops it.
- **Start.** At start the drone retrieves tokens from a `work` that is still running, stops both tools and ends leftover sign-ins as `abgelaufen`.
- **Tokens in the script.** The drone passes the encrypted tokens to the runner in the order. The script writes them to the tmpfs and then replaces itself with a fixed loop. After that there are no tokens in the process arguments any more.
- **Reconciliation only with a healthy kernel.** If the kernel does not answer or answers incompletely, the reconciliation aborts and deletes nothing. It processes at most 20,000 connections.

## Fetching mails

### The mailbox at `mail`

For every confirmed entry without a mailbox the drone calls the operation `makeMailbox {id}` of the module, and the module calls `createConnectionMailbox` at `mail`. With a module before 0.14.1 the drone calls `mail` itself.

- `mail` answers with `{mailbox, created, adopted, reader}`. Of this the drone uses only `mailbox`, the ID of the mailbox.
- If `mail` has an orphaned mailbox of the same address, `mail` adopts it for the new connection (`adopted: true`).
- The drone writes the ID into its entry and reports it to the module with `mailboxCreated`. The module sets it once. It refuses another ID with `pz.mailbox_differs`; the log then says "Postfach … nicht gemeldet" (mailbox … not reported).
- If the creation fails, the error is in the log ("Postfach für …", mailbox for …). The drone retries after one hour. A restart of the drone retries immediately.
- With a repeated sign-in the mailbox of the entry is kept.

`mail` can refuse the operation with these codes: `mail.connection_unavailable`, `mail.connection_not_ready`, `mail.connection_mismatch`, `mail.mailbox_access`, `mail.connection_fixed`, from `mail` 0.22.5 on also `mail.connection_unplaced`. Their meaning is in the documentation of the `mail` module. The drone treats all of them the same: log, new attempt after one hour.

`mail.connection_unplaced` means that the connection does not have exactly one room of its own: somebody placed it in a second room. Take it out of the room where it does not belong; the next attempt then creates the mailbox. The folder of tasks in which a connection lies while a task is open does not count.

### Read-only

When fetching, the drone talks to `work` only with these commands: `LIST`, `EXAMINE`, `UID SEARCH`, `UID FETCH` of the sizes and `UID FETCH` with `BODY.PEEK[]`.

- No `STORE`, no `EXPUNGE`, no `MOVE`, no `COPY`, no `SELECT`, no `FETCH` without `PEEK`. A test of the drone secures this.
- DavMail does not treat `EXAMINE` as read-only. `BODY.PEEK` alone protects the "read" flag. Check this at commissioning with an unread test mail.

### Sequence

- **Folders.** All except non-selectable folders, trash, junk, drafts and outbox including subfolders. The drone recognises them by the special-use flags and by fixed names, German and English.
- **From when.** `UID SEARCH` with `SINCE` from `importSince` of the connection. Only the date counts.
- **Handover.** Per message one upload to the kernel, with an upload token of its own that the drone fetches and renews, then the operation `import` of `mail` with mailbox, folder, time of receipt, flags and the origin `imap`. Up to version 0.6.0 the drone gave no origin; the mails fetched until then keep `import`.
- **Key.** The import carries an idempotency key made of connection, mailbox, folder, UIDVALIDITY and UID. A repetition creates no second object.
- **Duplicates.** If `mail` rejects a message as a duplicate, it counts as done. The drone then has `mail` note at the mail there the folder it was found in (`addSource`), for example after the person has moved it. If that fails, the log says so once per slice ("Fundort nicht vermerkt", place not noted); the fetching goes on, and the drone does not repeat the note.
- **Large messages.** A message over 16 MiB goes to the kernel in parts of 8 MiB while it is read, so the drone never holds it as a whole. The limit is the one of the kernel. `mail` stores such a message uncut; the cutting drone of `mail` has to run so that subject, texts and attachments appear.
- **Large messages left out before.** Up to version 0.3.0 the drone left out messages over 16 MiB. After the update it looks them up once per folder and fetches them. For this it asks for the sizes of all messages since the chosen start, in the usual time slices; a large mailbox takes several. The log names their number. Messages between 10 and 16 MiB can be read once more and count as already present. Other folders of the connection wait while a folder catches up.
- **Refused messages.** What `mail` or the kernel refuses is reported (`import/pz.import_refused`) and tried again after 1 hour, 4 hours, then daily. The log contains folder, UID and reason, no subject.
- **Precondition.** The drone fetches only if the connection is `verbunden`, the sign-in counter matches the entry and the mailbox at `mail` is known.

### Time slices

- Per cycle the drone fetches for at most 30 seconds, across all connections together. The connections take turns.
- Per connection and slice at most 50 messages or 64 MiB.
- After every message the drone checks the deadline and a shutdown signal.
- It queries the sizes per batch of 50 messages.
- The progress remembers the folder at which the slice ended. The next one continues there.
- If a pass has not reached its end, it continues in the next cycle (`importState = läuft`). When everything has been looked at, the connection's turn comes again after 5 minutes.
- A large mailbox thus stretches over many cycles. During this time every cycle takes up to 30 seconds longer. Sign-ins, disconnects and deposits get their turn in between.

### Errors and retries

- **New messages first.** Per folder new UIDs come first, then due retries. A permanently refused message does not hold up new ones.
- **Refused message.** It stays in the progress and is retried at growing intervals: after 1 hour, after 4 hours, then daily. It is never given up automatically. The same holds if the mail server refuses a single message (`NO`/`BAD`, no content). If the line breaks three times while fetching the same message, it likewise counts as refused (`imap.line`). If the kernel answers the import of the same message with 500 three times, the drone puts the message back (`kernel.failed`) and goes on with the next one. It retries such a message every hour for a day, then daily. After an outage of less than a day in which the kernel answered 500 to everything, the messages put back come within about an hour. As long as one is open, the drone reports `importState = fehler` with `import/pz.import_refused`. The code is in the log once ("abgewiesen, später erneut", refused, again later). A retry uploads the message anew, with new keys.
- **Five identical errors in a row** with new messages end the pass: the cause is then not the message. The drone reports `importState = fehler`. The next attempt comes after 60 minutes.
- **Missing rights, a missing mailbox or one that takes no mails** (`rights.denied`, `object.not_found`, `mail.not_importer`, `mail.not_a_mailbox`, `mail.cannot_freeze`, `dms.channel_retired`, `room.protected`, answer 401 or 403 of the kernel) likewise pause the fetching of the connection for 60 minutes.
- **Network or kernel briefly gone** (timeout, answers 429 and 5xx, no room for uploads such as `upload.staging_full` or `ticket.too_many`, a paused mailbox (`dms.channel_paused`), IMAP errors): the slice ends, no message is put back (exception: 500 on the import of the same message three times, see "Refused message"). It continues after 5 minutes. The reported state does not change, except for a message put back.
- **A folder cannot be opened or searched:** the drone leaves it out in this pass and writes a line to the log.
- **Deleted message.** A message that disappears between search and retrieval counts as done.

The drone reports the state with `importState` only when it changes. An error is in the field `importError` of the connection with the class `import`; `lastError` stays reserved for the sign-in. With `läuft` or `fertig`, `importError` is cleared. The status of the connection stays `verbunden`.

About once an hour the drone also tells the module that it is there and which connections it fetches without trouble (`alive`). If that stays out for six hours, the administrators find it in their failure list: one entry when the drone is silent, otherwise one per mailbox. A pause counts as in order. `Lebenszeichen: …` in the log means that the report did not get through; the drone repeats it after 5 minutes.

### The progress

One file `<store>.import/<connection>.json` per connection.

- **Content:** per folder UIDVALIDITY, the next UID not yet looked at and the refused UIDs with number of attempts, next point in time and last code. In addition counters and the folder of the last slice.
- **No secret, no content.** The file contains folder names, but no mails, no addresses and no tokens. It is not encrypted, mode 600.
- **Writing:** after every recorded message, through an intermediate file with rename. If the writing fails, the slice ends.
- **UIDVALIDITY changes:** the drone looks at the folder from the beginning. `mail` rejects the duplicates.
- **Disconnecting:** the progress stays. After a repeated sign-in the drone continues there.
- **Removing:** the drone deletes the progress as soon as the module has deleted the connection.
- **Unreadable progress:** the drone writes the error to the log and retries after 60 minutes. Delete the file if it is damaged; the drone then fetches from the beginning.

## Shutdown

End the drone with `SIGTERM` (or `SIGINT`). A running fetch slice ends after the current message. The drone then finishes the running cycle and after that:

1. retrieves the renewed tokens from `work`;
2. stops `work`. DavMail ends, the wrapper deletes the token file;
3. stops `signin`;
4. writes "angehalten" (stopped) and exits.

If the retrieval fails, the drone stops anyway. Then the last renewal of a token can get lost.

Give the drone enough time before the runtime kills it. Stopping waits up to 60 seconds per tool, and a running cycle ends first. Added to this is the retrieval with up to three attempts. Set the grace period to 5 minutes.

**Order:** End the drone first, then the tools. If the tools are already gone, the drone can retrieve nothing.

**Hard end (`SIGKILL`, crash, power failure):** The tools keep running and hold the injected tokens. Start the drone again as soon as possible, or end the tool containers by hand. When a tool container ends, the tmpfs with the tokens disappears.

A sign-in that runs during shutdown does not end in the kernel immediately. It ends as `abgelaufen` as soon as the drone starts again, otherwise through the timeout of the module after up to 30 minutes. The person starts it again.

## Logs

The drone writes to standard error, one line per event with the prefix `postzugang:`.

**What is in the log:**

- start and end, version, name of the tenant;
- IDs of connections, sign-ins, mailboxes and deposits;
- results as a pair of class and code, such as `target/pz.upn_differs`;
- events at the work process: injected, ended when idle, ended unexpectedly, stopped as orphaned;
- the fetching per connection ("Holen <ID>: …"): number of new, already present and skipped messages, skipped and refused messages with folder name, UID and code, reasons for a pause;
- the creation of the mailbox at `mail` with its ID or the error;
- errors of the reconciliation, always with "nichts gelöscht" (nothing deleted);
- errors of kernel and runner in shortened form. They can contain the addresses of kernel and runner.

**What is never in the log:**

- tokens, neither in plain text nor encrypted;
- IMAP passwords, the secret, the key of the store;
- the token of the drone account;
- device codes;
- e-mail addresses of people;
- contents and subject lines of messages.

Folder names of the mailboxes are in the log when fetching. They can contain names of people or matters. Treat the log accordingly.

The drone shortens error texts of the kernel to a filtered code. From the runner it takes over at most 100 characters.

**Logs of the tools.** DavMail writes its log to the tmpfs of the tool. In the tool `signin` it contains, during a sign-in, the device code and the data from Microsoft about the signed-in account (name, identifiers, granted rights). The drone reads from it and checks the sign-in with it. The wrapper deletes the logs when DavMail ends. Do not route the files under the working directory of the tools into a log collection. Do not set DavMail to more verbose levels: it then writes sign-in data to the log. The drone sets the levels itself, and they are fixed.

## Error codes

The drone reports only fixed pairs of class and code to the kernel, never free text.

### Sign-in (field `result` of the sign-in, `lastError` of the connection)

The values have the form `{"class":…,"code":…}`. The sign-in ends as `abgelehnt`, except where another status is noted.

| Class/code | Meaning | What to do |
|---|---|---|
| `kernel/pz.start_refused` | The kernel did not accept the start (sign-in no longer waiting, or the drone is not named). | Check `setDrone` and the drone account. |
| `kernel/pz.no_owner`, `kernel/pz.no_generation` | The answer of the kernel was incomplete. | Check the version of the module. |
| `target/pz.bad_address` | The address does not follow the supported pattern. | See [Unsupported addresses](../tenant-admin/README.md#unsupported-addresses). |
| `target/pz.mailbox_connected` | In the store another connection already has an entry for this address. Checked before DavMail starts and once more before the entry is written. The existing entry stays untouched. | Remove the other connection, or wait for the reconciliation if it is already removed. |
| `drone/pz.template` | A value did not fit into the script template. | Check `PZ_WORKDIR` and `PZ_DAVMAIL`. |
| `drone/pz.signin_busy` | The runner in `signin` did not become free. | Check the tool `signin`, restart it if necessary. |
| `drone/pz.signin_start` | DavMail in `signin` did not come up within 2 minutes. | Check image, memory, `PZ_DAVMAIL`. |
| `drone/pz.second_code` | A second code appeared in the same run. Aborted as a precaution. | Check the network of the tenant: nobody except the drone may reach IMAP in `signin`. |
| `kernel/pz.code_refused` | The kernel did not accept the code after several attempts. | Check the kernel. |
| `kernel/pz.kernel` | The kernel was not readable for 2 minutes in a row. | Check the path to the kernel. |
| `time/pz.code_expired` | The code expired (`abgelaufen`). | The person starts again. |
| `user/pz.cancelled` | The person cancelled. Set by the module, status `abgebrochen`. | Nothing. |
| `user/pz.disconnected`, `user/pz.removed` | The person disconnected, or the connection was removed. Set by the module, status `abgebrochen`. | Nothing. |
| `auth/pz.signin_failed` | The sign-in at Microsoft did not succeed. Also when there is no path to Microsoft. | Check the outgoing network of `signin`. |
| `target/pz.claims_count_N` | The log contained N account statements instead of exactly one. | With `0`: check the DavMail version and the log setting. |
| `target/pz.claims_unreadable`, `pz.claims_no_name`, `pz.claims_no_tid`, `pz.claims_no_oid` | The data from Microsoft was unreadable or incomplete. | Check the DavMail version. |
| `target/pz.personal_account` | A personal Microsoft account. | Use an account of the organisation. |
| `drone/pz.no_token_file`, `drone/pz.token_file` | The token file was missing or did not follow the pattern. | Check the DavMail version. |
| `target/pz.upn_differs` | An account other than the address of the connection was signed in. | The person signs in with the account of the mailbox. |
| `target/pz.bad_tid` | The ID of the directory was not a valid identifier. | Check the DavMail version. |
| `target/pz.scopes` | Microsoft granted other rights than requested. | Check the consent for the app in the Microsoft directory. |
| `drone/pz.store` | The store could not be written. | Check volume and space. |
| `drone/pz.inject` | `work` could not be started with the new entry. | Check the tool `work`. |
| `notice/pz.notice_login`, `notice/pz.notice_failed` | The notice mail could not be written after three attempts. At the first sign-in the drone removed the entry, at a repeated one it restored the previous one. | Check the outgoing network of `work`. |
| `kernel/pz.done_refused` | The kernel did not accept the completion. Reasons: the sign-in had expired or been cancelled in the meantime (`pz.wrong_state`), or the module refused the account (`pz.other_account`, `pz.account_mismatch`). The drone looks at the connection and retries up to three times; then it discards the new token. With a repeated sign-in the previous entry stays valid, otherwise the entry goes. It does not pass on the code of the module. | The person starts again. With `pz.other_account` only a new connection helps. |
| `drone/pz.drone_restarted` | The drone was restarted during the sign-in (`abgelaufen`). | The person starts again. |
| `drone/pz.panic` | Internal error in the sign-in thread. | Save the log, report the error. |

### State of the connection (`lastError`, `importError`)

| Class/code | New status | Meaning |
|---|---|---|
| `auth/invalid_grant` | `abgelaufen` | Microsoft refuses the token. The person signs in again. |
| `auth/pz.refresh_failed` | `fehler` | The renewal failed three times for another reason. |
| `drone/pz.no_entry` | `abgelaufen` | The kernel shows `verbunden`, the drone has no matching entry. |
| `import/pz.import_refused` | stays `verbunden` | `mail` or the mail server refused at least one message; it is retried. `importState` is `fehler`. |
| `import/pz.import_infra` | stays `verbunden` | The fetching has been failing for over an hour because of network, mail server or kernel. The log names the reason. |
| `import/pz.import_folder` | stays `verbunden` | A folder could not be opened or searched. The log names it. |
| `import/pz.no_import_since` | stays `verbunden` | The connection has no valid `importSince`; nothing is fetched. |
| `import/pz.mailbox_differs` | stays `verbunden` | The mailbox in the kernel is another one than that of the drone. Nothing is fetched. |
| `import/rights.denied`, `import/object.not_found`, `import/pz.import_stopped` | stays `verbunden` | The drone account lacks the right at `mail`, or the mailbox is missing. The fetching rests for 60 minutes. Check the profile `mail:fetcher` (without a room) and the mailbox. |
| `import/dms.channel_retired`, `import/mail.…` | stays `verbunden` | The mailbox takes no mails. The fetching rests for 60 minutes; no message is skipped. |
| `import/pz.import` | stays `verbunden` | Stands in for a code from `mail` that was empty or unusable; the drone shows the code from `mail` itself otherwise. |
| `import/pz.import_same_failure` | stays `verbunden` | Five new messages in a row failed with the same code. The fetching rests for 60 minutes. The code is in the log. |

The rows with the class `import` are not in `lastError` but in the field `importError`, together with `importState` `fehler`.

A network outage never changes the status. This includes timeouts, refused or broken connections, TLS errors and the answers 502, 503 and 504.


### Answers of the module to the drone

Only the drone sees these codes. They are not on the connection, and only partly in the log: the drone does not write the answer to `signInDone` to the log.

| Code | Operation | Meaning |
|---|---|---|
| `pz.other_account` | `signInDone` | Directory or account differ from the first sign-in of the connection. A connection stays with its first Microsoft account. |
| `pz.account_mismatch` | `signInDone` | The reported account is not the address of the connection. |
| `pz.wrong_state` | `signInStart`, `signInCode`, `signInDone`, `forgotten` | Sign-in or connection are not in the matching status. |
| `pz.mailbox_differs` | `mailboxCreated` | The connection already carries another ID of a mailbox. The module keeps the first one. |
| `pz.not_the_drone` | all | The account is not the named drone account. |
| `pz.bad_code_kind` | `signInCode` | Unknown kind of code; only `ms-devicelogin` exists. |
| `pz.bad_user_code` | `signInCode` | The code does not have 4 to 16 characters `A-Z`, `0-9` or `-`. |

If the drone reports an error without a code, the module stores `pz.unknown`.

Any caller can also receive `pz.unknown_operation` (no such operation) and `pz.system_only` (the operations `setup`, `expireSignIns`, `deleteEndedSignIns` and `checkTasks` run only by the module itself, on activation, upgrade and schedule).

### Deposit (report to the `mail` module)

"Later" means: the drone reports `retry`, `mail` submits the order again. "Final" means `failed`: nothing was written. "Unclear" means: the draft may lie in the mailbox, or the person has already sent or moved it. The drone does not write it again; the person looks into the mailbox and deposits again if needed.

If the kernel or `mail` refuses the report itself, the log says `Meldung: Kern 400: …`. The order then rests for 1, 5, 15, then 60 minutes while the others go on. This is what happens while the room of the mailbox is closed (`room.protected`): the draft is written at most once, and its result is reported after the room is opened. If 100 orders or more rest at the same time, the others can wait behind them until fewer rest.

From version 0.6.0 depositing needs `mail` 0.22.4 or later: before it writes, the drone has `mail` note that it begins (`beginDeposit`). When a later attempt finds this note, the drone only searches; every "final" of the table then becomes "unclear".

| Class/code | Kind | Meaning |
|---|---|---|
| `target/pz.connection_invalid` | final | One of the checks on the connection failed. One code for all cases: not `verbunden`, counter or address do not match, no entry, no confirming account, the target is not the mailbox of the connection, or the drone does not know the mailbox of the connection yet. |
| `target/pz.confirmation_stale` | final | The confirmation is older than 7 days, its point in time is missing or lies more than 5 minutes in the future. |
| `auth/pz.expired` | final | The token is no longer valid. The connection becomes `abgelaufen`. |
| `auth/pz.refresh_failed` | later, final the third time | The renewal failed. Next attempt after 5 minutes at the earliest. |
| `pending/pz.not_yet_injected` | later | The entry is not in `work` yet. This happens after a restart of `work` or with collected injecting, not after a sign-in. The drone reports `retryAfter 60`: `mail` waits 60 seconds. At `mail` the class `pending` does not count as an attempt for up to 30 minutes. |
| `pending/pz.work_restart`, `drone/pz.work_start` | later | `work` could not be stopped or started, or its log was not readable and `work` restarts. `pz.work_restart` comes with `retryAfter 60` and the class `pending`. |
| `network/pz.login` | later | The login to `work` failed without a recognisable reason, mostly network. |
| `kernel/pz.kernel` | later | The connection was not readable in the kernel. |
| `kernel/pz.bad_eml`, `pz.fingerprint_mismatch`, `pz.bad_deposit_id`, `pz.deposit_id_not_in_message`, `pz.bad_target`, `pz.bad_flags` | final | The order is not consistent in itself. The drone writes only exactly the confirmed bytes. |
| `target/pz.no_uidvalidity`, `target/mail.folder_mismatch` | final | The target folder is missing or is no longer the same. |
| `server/pz.list`, `pz.examine`, `pz.search`, `pz.over_quota`, `pz.unavailable` | later | The mailbox did not answer as expected or is full. |
| `server/pz.too_big` | final | The message is too large for the mailbox. |
| `server/pz.append_refused` | final or later | The mailbox refused the message. Later, when it refused only after it had taken the message: the next attempt searches. |
| `server/pz.unverifiable` | later | The mailbox took the message, but the drone does not find it yet. The next attempt searches. |
| `target/mail.folder_mismatch` after writing | unclear | The mailbox took the message, but the folder is no longer the same. |
| `server/pz.begun_not_found` | unclear | An earlier attempt began and did not report a result, and the draft is not in the folder. |
| `kernel/pz.begin_refused` | later | `mail` did not note the beginning, so nothing was written. If it stays, `mail` is older than 0.22.4: update `mail`. |
| `kernel/pz.begin_lost`, `pz.lock_too_old`, `pz.begun_elsewhere` | later | No answer from `mail`, too little time left, or another attempt has begun. This attempt wrote nothing. After `pz.begin_lost` the next attempt may end as unclear. |
| `network/pz.append_io` | later | The connection broke while writing. The drone signs in again and searches: if the draft is there, it counts as deposited, otherwise the next attempt searches once more. |
| `config/pz.no_credentials`, `pz.bad_credential_ref`, `pz.credential_mismatch`, `pz.tls_not_built`, `network/pz.connect` | later | The mailbox in `mail` does not use an access through Postzugang. The drone treats it as a test access and never deposits. Not intended in operation. |

Only in the older mode `PZ_MODE=lan`, which does not belong in operation, do `config/pz.access_not_supported`, `config/pz.davmail_deposit_disabled` and `auth/pz.not_connected` appear.

When finding the drafts folder, `target/pz.drafts_folder_missing`, `pz.no_drafts_folder` and `pz.drafts_ambiguous` also appear in the log of the drone.

For the deposit the following holds:

- In the order `mail` delivers the time of the confirmation (`confirmedAt`), the confirming account (`confirmedBy`) and the mailbox (`mailbox`). If one of them is missing, the drone refuses.
- The drone does not check who confirmed. `mail` decides who may confirm, by the rights of the room.
- The mailbox of the order must be the one that the drone holds for the connection in its store. This also holds for finding the drafts folder.
- Until the drone has had the mailbox created at `mail`, every deposit through the connection fails for good.

The class `pending` means: the drone will be ready in a moment. `mail` does not count such reports as an attempt for up to 30 minutes.

## The test kit does not belong in the product

The program has a feature `testkit`. It serves only the test without Microsoft and can create entries bypassing the kernel.

- Build the product without `--features testkit`. The feature is not a default.
- A program with the test kit reports "TESTBAUSATZ, nicht für den Betrieb" (test kit, not for operation) at start. Check the start line after every replacement of the program.

`deploy/mandant/README.md` describes the stack for operation.

## Known open points

- **Failed drone, up to 24 hours.** The wrapper in the tool knows no upper limit without a sign of life from the drone. If the drone fails, DavMail keeps running in `work` with the injected tokens until the drone starts again or the order of the runner ends after 24 hours. Monitor the drone and restart it automatically.
- **Behaviour of the runner at the time limit.** Whether DavMail also reliably ends after 24 hours is not proven. Fetching uses `work` about every 5 minutes; the idle time then no longer ends `work`. The case occurs as soon as no sign-in and no injecting has restarted `work` for 24 hours.
- **No TLS to the kernel.** See [Networks](#networks).
- **Accounts from two directories not tried.** The renewal through `organizations` is not yet proven with accounts from two Microsoft directories in the same `work`.
- **"Read" stays unchanged: proven only in the test.** That fetching does not set the flag on a real mailbox will only be shown by the run against Microsoft. See [Read-only](#read-only).
- **Sign-in at Microsoft in the runtime test.** The steps without Microsoft are tested, the fetching against an IMAP replica. The sign-in with a real account, the renewal and the retrieval of real tokens are not yet proven in the runtime test in this version.
- **`UIDNEXT` is not used.** In every pass the drone searches every folder from the next UID on.
- **Refused account at a repeated sign-in.** If the module refuses the completion of a repeated sign-in, the drone restores the previous entry; the earlier access stays. The notice mail of the refused sign-in is already in the mailbox.
- **Memory of `work`.** The JVM gets 512 MiB of heap with a container limit of 768 MiB. DavMail loads a message as a whole before it sends the first byte. Very large messages (Exchange allows up to 150 MB) are not tried with DavMail yet. The drone waits up to 5 minutes for such a message; if the line breaks three times, the message counts as refused.
- **A large message holds the cycle.** While it is transferred, sign-ins, deposits and other connections wait.
- **Retrieval only every 30 minutes.** If `work` crashes between two retrievals, a renewed token can get lost. The connection can then become `abgelaufen`.
- **Disconnecting with a failed retrieval.** If the drone cannot retrieve the tokens from `work` on disconnecting, it waits up to three cycles. After that it stops `work` anyway: the wish of the person comes first. The disconnecting then takes longer, and the last renewal of the tokens of other people can get lost.
- **Hanging runner.** A runner that does not answer holds up every cycle by 60 to 70 seconds.
- **The DavMail log in `work` grows.** It is not rotated. If it is larger than 4 MiB, the drone does not guess: it reports `pending/pz.work_restart` and restarts the work process at the next collected injecting, with a fresh log.
- **Order of the sign-ins.** The drone takes a waiting sign-in, not necessarily the oldest. After a restart it ends at most 50 leftover sign-ins per run; the timeout of the module ends the rest.
- **Many messages when the kernel fails.** If the kernel does not answer, the drone writes "Abgleich abgebrochen, nichts gelöscht" (reconciliation aborted, nothing deleted) to the log in every cycle.
- **`checkedAt` of the connection.** The field shows the time of the last sign-in. The drone does not update it after successful use.
- **Older operating mode in the program.** `PZ_MODE=lan` is still included. Do not set it.
- **Unsupported addresses.** Sign-in names with an apostrophe, `#EXT#` or characters outside ASCII. See [tenant administrator guide](../tenant-admin/README.md).
