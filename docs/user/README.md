# Postzugang for people

You connect a Microsoft 365 mailbox to a room in i3cm. After that i3cm fetches the mails of this mailbox and can deposit drafts in it. Every deposit is confirmed beforehand in `mail`, by a person or an agent that may write the draft.

The text mentions the **drone**. This is the program that serves Postzugang for your tenant: it carries out the sign-in, keeps the access, fetches the mails and deposits the drafts. The **tool** is the part of the drone that talks to Microsoft.

In the user interface the page is called **Mail access**; Postzugang is the name of the product. This guide uses the texts of the English user interface. Status values are stored as German words. This guide shows them literally and adds the text of the interface in parentheses.

## What you need

- An i3cm account as a person.
- The right to create connections in the room you want (profile `postzugang:connector`). The administrators assign it.
- The sign-in data of the mailbox at Microsoft. The mailbox belongs to an account of an organisation. Personal Microsoft accounts do not work.

The address of the mailbox need not be the address of your i3cm account. You can connect several mailboxes, also from different Microsoft directories.

**Consider before connecting:** Anyone with rights to the room can read the mails of every mailbox connected there. Choose the room accordingly.

## Connecting a mailbox

You give four values when connecting:

| Value | Meaning |
|---|---|
| Room (`room`) | The room in which the connection lives. Required. |
| Address (`address`) | The sign-in name of the mailbox at Microsoft, such as `name@example.org`. Required. i3cm writes it in lower case. It cannot be changed later. |
| Fetch from (`importSince`) | The drone fetches mails from this point in time on. Required. The point in time lies in the past. The page suggests three days back; a few days are enough for a first try. Only the date counts for the search in the mailbox. It cannot be changed later. |
| Label (`label`) | A display name, one line, at most 200 characters. Optional. |

The operation is called `connect`:

```
connect {"room": "<ID of the room>", "address": "name@example.org", "importSince": "2026-11-04T00:00:00Z", "label": "Accounting"}
```

On the page **Mail access** a form asks for the four values. You choose the room from the list of rooms you may read (without the rooms of the modules); if it is missing there, enter its ID. As "Fetch mails from" the page suggests the day three days ago; the start of the day (UTC) counts. **Connect** calls `connect`.

After that:

1. Open the view **Connections** in the tree and there your connection. The sign-in is below it; open it. While it runs, the page reloads itself every 5 seconds.
2. The sign-in first shows "Waiting" or "Requesting code". The drone handles one sign-in at a time. If others are ahead of you, wait.
3. As soon as "Enter the code" appears, you see a code ("Code") and the time until which it is valid ("Valid until"). The code is valid for at most 15 minutes.
4. Open `https://microsoft.com/devicelogin`. Enter the code. Sign in with the Microsoft account of the mailbox.
5. Microsoft names the application **DavMail** and asks for your consent. It requests access to the mails (read and write) and a permanent sign-in. Sending mails is not part of it.
6. After a short time the connection shows "Connected". The notice mail is in the inbox of the mailbox (see below).
7. Shortly afterwards the `mail` module creates a mailbox for the connection, and the drone starts fetching.

i3cm shows the link to Microsoft as a fixed text. It never comes from outside. Enter the code only on the Microsoft page.

The view **Connections** shows every connection you may read. With the profile `connector` these are the ones in the rooms where you hold it, and below. You see only your own sign-ins; administrators see all of them. Sign-ins that have ended disappear after 30 days.

### Where the sign-in and the code are stored

The connection lives in the chosen room. The sign-in with the device code lives in your own room in the module. Only you, the administrators and the drone see the code. Other people with rights to the room of the connection do not see it.

### Rules for the sign-in

- Sign in with exactly the account whose address the connection carries. The drone refuses any other account and discards the sign-in (`pz.upn_differs`).
- **Do not pass the code on. Never enter a code at Microsoft that you did not request yourself.** Anyone who gives you a code wants to pull your mailbox into their room.
- You can start at most 5 sign-ins per hour, across all your connections.
- **Cancel** (operation `cancelSignIn`) ends a running sign-in. Only the person who started it can cancel it. The connection falls back to the state before.
- If the code expires, the sign-in ends as "Expired". Then start again.
- If a sign-in waits longer than 30 minutes without a code arriving, it ends as "Expired". Report this to the administrators: the drone is then probably not working.

### A mailbox at most once per tenant

If the address is already connected in the tenant, `connect` refuses with `pz.mailbox_connected`. The message names neither the room nor the connection. Ask the person who connected the mailbox for rights to their room.

This holds in every state of the other connection, including "Disconnected", "Expired" and "Error". The address becomes free only when that connection is removed.

One exception: a connection that was never "Connected" and whose sign-in has ended does not hold the address. The next `connect` with the same address deletes it and creates a new one, no matter who calls it. This way a mistyped or foreign address does not stay occupied.

### The notice mail in the mailbox

After every successful sign-in an unread message is in the inbox of the mailbox. It also arrives with every repeated sign-in.

- Sender: `i3cm Postzugang <postzugang@invalid>`
- Subject: "Postfach mit i3cm verbunden" (mailbox connected to i3cm)
- Text:

```
Achtung: Geben Sie bei Microsoft nur Codes ein, die Sie selbst angefordert haben.

Dieses Postfach wurde am <Datum und Zeit> (UTC) mit i3cm verbunden. i3cm holt ab jetzt die Mails dieses
Postfachs und kann Entwürfe darin ablegen.

Mandant: <Name des Mandanten>
Raum: <Name des Raums>
Angefordert von: <Name> (Login <Login>)

Wenn Sie das nicht veranlasst haben: Entziehen Sie den Zugriff unter
https://myaccount.microsoft.com im Abschnitt Apps. Die App heißt dort "DavMail".
```

English rendering (not sent):

```
Attention: At Microsoft, enter only codes that you requested yourself.

This mailbox was connected to i3cm on <date and time> (UTC). From now on i3cm fetches the mails of this
mailbox and can deposit drafts in it.

Tenant: <name of the tenant>
Room: <name of the room>
Requested by: <name> (login <login>)

If you did not initiate this: revoke the access at
https://myaccount.microsoft.com in the section Apps. The app is called "DavMail" there.
```

In addition:

- "Angefordert von" (requested by) names the person who started this sign-in.
- The only link is the fixed one to Microsoft. Nothing in it comes from outside.
- The inserted values contain only letters, digits, spaces and `.,-_@()'`, at most 80 characters each. If a value is missing, "(unbekannt)" (unknown) stands there.
- The notice mail is mandatory. If the drone cannot deposit it after three attempts, the connection does not become "Connected", and the drone discards the new token. With a repeated sign-in the previous access then stays valid.
- The drone later fetches the notice mail too, like any other mail.

**If you find such a message without having connected yourself, or if it names a foreign room or a foreign person:** revoke the access at Microsoft (see below) and report the incident to the administrators. The notice mail reveals a connection that someone set up without your consent. It does not prevent it.

### If the sign-in fails after you entered the code

Then Microsoft may already have granted the access although i3cm discarded it. Remove the application DavMail at Microsoft (see below). Then start again.

## Signing in again

For an existing connection `signIn` starts a new sign-in:

```
signIn {"id": "<ID of the connection>"}
```

- Anyone who may operate the connection may call it. This need not be the person who created it.
- The sign-in and the code live in the own room of the person who calls `signIn`.
- The connection stays with the Microsoft account of its first sign-in. i3cm refuses another account. Another mailbox is a new connection.
- If the repeated sign-in fails, the connection falls back to the state before. The previous access stays with the drone.
- After success you confirm open deposits again.

In the view **Connections** the button **Sign in again** on the connection calls `signIn` after a confirmation prompt.

## Fetching mails

After the first successful sign-in the drone has the `mail` module create a mailbox for the connection. It fetches the mails into it.

- **Read-only.** The drone reads the messages. It sets no flag, moves nothing and deletes nothing. Unread mails stay unread.
- **Which folders.** All except trash, junk, drafts and outbox, including their subfolders.
- **From when.** From the point in time you gave when connecting.
- **In small steps.** A large mailbox needs many passes. New mails come first. When everything is fetched, the drone checks about every 5 minutes.
- **Large mails.** The drone fetches messages of any size. A message over 16 MiB first appears without subject, sender and text; a drone of the `mail` module fills them in later.
- **Who sees the mails** is governed by the rights of the room and the `mail` module.
- **On disconnecting** the fetching ends. The fetched mails stay in `mail`. After a repeated sign-in the drone continues where it stopped.
- **Fetched mails are kept unchanged.** `mail` freezes every incoming mail on import; nobody can change or delete it there. This includes unwanted mail in the inbox that Microsoft did not file as junk. *Open question:* how such mail is taken out of lists and search without deleting it is not decided yet.

The fetch state is on the connection (`importState`):

| State (display) | Meaning |
|---|---|
| `aus` (Off) | Nothing fetched yet, or the fetching is paused. |
| `läuft` (Running) | A pass has not reached its end yet. |
| `fertig` (Up to date) | Everything up to now is fetched. |
| `fehler` (Error) | `mail` refused at least one message, or the drone had to stop fetching. The code is under "Fetching error". The drone still keeps fetching new mails. It retries refused messages after 1 hour, after 4 hours and then daily. |

The view **Connections** shows it on the connection as "Fetching", together with "Fetching error".

### Pausing the fetching

You can stop the fetching of a mailbox for a while without disconnecting it. The sign-in stays, so you need no new code afterwards.

1. Choose **Pause fetching** on the connection. Anyone who may operate the connection, who created it, or who administers the tenant may do that.
2. Within seconds the drone fetches no more mails. The connection stays "Connected" and shows since when it is paused. Drafts are still deposited.
3. Choose **Resume fetching** when mails should come in again. Anyone who may operate the connection may do that. After a minute or two the drone goes on where it stopped and fetches what arrived meanwhile.

Example: the room "Accounting 2026" is to be closed. Somebody pauses the fetching of the mailbox there, and the room is closed. When it is opened again, they choose **Resume fetching**, and the mails of that time come in.

A new sign-in does not end the pause. If a pause lasts for months, Microsoft can let the sign-in expire; then you sign in again.

## Depositing drafts

The drone deposits a draft only if all of these points hold:

- The connection is "Connected".
- The target is the mailbox that `mail` created for this connection. The drone never deposits into another mailbox.
- Someone has confirmed the deposit. The `mail` module decides who may confirm, by the rights of the room: any account that may write the draft, also an agent. It need not be the person who connected.
- The confirmation is at most 7 days old.
- There has been no new sign-in since the confirmation. After a new sign-in you confirm open deposits again.

While a new sign-in runs, deposits are not possible. This also holds if the sign-in was only started. Deposits whose turn comes during this time fail for good; if an earlier attempt had already begun, the deposit ends as unclear, and you look into the mailbox. The same holds in the first minutes after the first connecting, while `mail` has not yet created the mailbox.

After a restart of the drone or its tool the first deposit can wait a few minutes. i3cm retries by itself. If another person is signing in at that moment, a deposit can also wait briefly.

## Disconnecting

**Disconnect** (operation `disconnect`) deletes the token at the drone. The connection remains as an object and keeps holding the address.

1. Start **Disconnect** on the connection. Anyone who may operate the connection or who created it may disconnect.
2. The status becomes "Disconnecting". The drone deletes the token from its store and from the tool. This usually takes less than a minute, a few minutes if the tool has trouble.
3. After that the status is "Disconnected". i3cm reminds you to revoke at Microsoft.

A running sign-in ends on disconnecting. The fetching ends. The fetched mails stay.

Later you connect again with `signIn`.

## Removing

**Remove** (operation `remove`) deletes the token as on disconnecting. After that i3cm also deletes the connection with its sign-ins. The drone deletes its fetch progress.

The status is briefly "Removing". Then the connection is gone, and the address is free. You can connect the same mailbox again later, also in another room.

Postzugang does not delete the fetched mails and the mailbox at `mail`. If someone connects the same address again later, `mail` adopts this mailbox for the new connection. The mails fetched earlier are then in it again.

After removing, too, you have to revoke at Microsoft (see below). i3cm then no longer reminds you.

Anyone who may operate the connection or who created it may remove it, and so may the administrators.

## Revoking at Microsoft

Disconnecting and removing delete the token only in i3cm. Microsoft learns nothing of it. A copy of the token would stay valid at Microsoft until it expires or is revoked. Therefore, after disconnecting and after removing, also revoke there:

1. Sign in at `https://myaccount.microsoft.com` with the account of the mailbox.
2. Open the section Apps.
3. Remove the application **DavMail**.

Notes:

- Microsoft determines the name and place of these settings. They can change. If in doubt, ask the administration of your Microsoft directory.
- If you also use DavMail yourself, for example on your computer, the revocation affects this use too. You sign in there again afterwards.
- If you suspect misuse: also have all sessions of the Microsoft account signed out, and change the password.

## The statuses of the connection

| Status (display) | Meaning | What you do |
|---|---|---|
| `getrennt` (Disconnected) | Nothing is fetched or deposited any more. After disconnecting or after a first sign-in that did not succeed. | Sign in again if needed. After disconnecting: revoke at Microsoft. |
| `anmeldung` (Signing in) | A sign-in is running. | Enter the code at Microsoft or cancel the sign-in. |
| `verbunden` (Connected) | The drone holds a valid token. Fetching and deposits are possible. | Nothing. |
| `abgelaufen` (Expired) | The token is no longer valid, or the drone no longer has one. Reasons: Microsoft revoked it or let it expire, the password was changed, the store of the drone was lost. | Sign in again. Until then the connection carries a task for the person who connected the mailbox. |
| `fehler` (Error) | The drone could not renew the token several times, for a reason other than expiry. The code is under "Last error". | Sign in again. Until then the connection carries a task for the person who connected the mailbox. If that does not help: ask the administrators and name the code. |

In `anmeldung` you cannot start a new sign-in. After disconnecting or removing, the drone deletes the token, usually within a minute; until then a new sign-in answers `pz.busy`, and a connection to be removed is still in the list as `getrennt`.

If the drone has not deleted the token after a day, the connection carries the task "Postfach <address>: Zugriff bei Microsoft entziehen" (revoke the access at Microsoft). Then do that yourself, as described above, and close the task.

The task is called "Postfach <address>: neu anmelden" and is assigned to the person who connected the mailbox. It goes away by itself when the sign-in worked, or when you disconnect or remove the connection. Closing it does not replace the sign-in: it is opened again within an hour. Whether you find it in your list of tasks depends on the version of `tasks` and on your rights in the room of the connection.

A network outage alone does not change the status. Fetching and deposits then wait and are retried.

An account that is deactivated or whose address changes no longer disconnects a connection. The connection belongs to the room, not to the person.

"Last error" on the connection and "Result" on the sign-in show a pair of class and code, such as `{"class":"target","code":"pz.upn_differs"}`. The codes are listed below. A fetching error is under "Fetching error" instead, with the class `import`. The connection stays "Connected" in that case.

## The statuses of a sign-in

| Status (display) | Meaning |
|---|---|
| `wartet` (Waiting) | The drone has not started the sign-in yet. |
| `angefordert` (Requesting code) | The drone starts the tool and requests the code. |
| `code` (Enter the code) | The code is ready. |
| `fertig` (Done) | The sign-in succeeded. |
| `abgelaufen` (Expired) | The code expired, or the drone was restarted. |
| `abgelehnt` (Refused) | The drone discarded the sign-in. The code is under "Result". |
| `abgebrochen` (Cancelled) | The sign-in was cancelled, or the connection was disconnected or removed. |

After the end of a sign-in i3cm deletes the code from the object.

## Frequent messages

| Code | Meaning | What you do |
|---|---|---|
| `pz.person_required` | Your account is deactivated or not a person account. | Ask the administrators. |
| `pz.bad_params` | A value is missing or wrong: `room`, `importSince` (missing, unreadable or in the future) or `id`. | Check the call. |
| `pz.bad_address` | The address does not follow the supported pattern. | Check the address. Otherwise ask the administrators. |
| `pz.not_allowed` | You may not create connections in this room or change this one, or the room is closed. | Ask the administrators for the right, or to open the room. |
| `room.protected` | The room of the connection is closed (protected against writing). | Try again when it is open. |
| `pz.mailbox_connected` | The mailbox is already connected in the tenant. | Ask who connected it, and ask for rights to their room. |
| `pz.not_found` | The object does not exist, or you may not operate it. Both cases deliberately have the same answer. | Check ID and rights. |
| `pz.no_drone` | No drone is named for the tenant. | Ask the administrators. |
| `pz.sign_in_running` | A sign-in is already running for this mailbox. | Enter the code or cancel. |
| `pz.busy` | The connection is being disconnected or removed, or the same call ran twice at once. | Wait briefly. |
| `pz.too_many_signins` | More than 5 sign-ins in one hour. | Wait an hour. |
| `pz.broken_space` | Your own room for sign-ins is missing. | Ask the administrators. |
| `pz.upn_differs` | A Microsoft account other than that of the address was signed in. | Sign in again with the right account. Remove DavMail at Microsoft for the wrong account. |
| `pz.personal_account` | You used a personal Microsoft account. | Sign in with an account of an organisation. |
| `pz.code_expired` | The code expired. | Sign in again. |
| `pz.signin_failed` | Microsoft did not complete the sign-in, or the network failed. | Sign in again. |
| `pz.notice_failed`, `pz.notice_login` | The notice mail could not be written into the mailbox. The drone discarded the new token. | Sign in again. Remove DavMail at Microsoft if it keeps failing. |
| `invalid_grant` | Microsoft ended the access, for example after a revocation or a password change. | Sign in again. |
| `pz.refresh_failed` | Microsoft did not renew the token several times. | Sign in again. |
| `pz.no_entry` | The drone no longer has the token. | Sign in again. |
| `pz.cancelled`, `pz.disconnected`, `pz.removed` | The sign-in was cancelled, the connection disconnected or removed. | Nothing. |
| `pz.drone_restarted` | The drone was restarted during your sign-in. | Sign in again. |
| `pz.done_refused` | The kernel did not accept the completion. Reasons: the code had expired in the meantime, or the Microsoft account differs from the one of the first sign-in of this connection. The drone discarded the new token; with a repeated sign-in the previous access stays valid. | Sign in again. If it persists: ask the administrators. |
| `pz.scopes` | Microsoft granted other rights than requested. | Ask the administrators. |
| `pz.second_code`, `pz.signin_start`, `pz.start_refused` | A fault at the drone or its tool. | Sign in again. If it persists: ask the administrators. |
| Field `importError` | The fetching reports an error, such as `pz.import_refused`: `mail` or the mail server refused a message. | Ask the administrators and name the code. |

Name all other codes to the administrators. The operator finds them in [operator guide](../operator/README.md).

