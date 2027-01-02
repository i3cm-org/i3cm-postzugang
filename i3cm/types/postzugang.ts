import { ns, indexed, unique, requires, noFreeze, notClonable, retries, failureContext, Ref, DateTime, Enum, Int } from "@i3cm/lib";
import { Room, PersonAccount, DroneAccount } from "@i3cm/base";

/**
 * The room of one person in the module: it holds the person's sign-ins (and connections from
 * before rooms were chosen). The
 * operation `connect` creates it on the first call; only the module writes it. Whoever is `owner`
 * reads what lies in `room` (profile `owner`). `ownerId` is the account id of the person, a plain
 * string: a reference would keep the account from being deleted.
 */
@ns("postzugang") @noFreeze @notClonable
export class Space {
  @unique @indexed ownerId?: string;
  /** No longer set (before 0.8.0); `setup` turns it into `ownerId`. */
  owner?: Ref<PersonAccount, "postzugangSpace", "0..1">;
  room!: Ref<Room, "roomSpace", "0..1">;
}

/**
 * A connection to one Microsoft 365 mailbox. It lies in a room; whoever may create connections
 * there connects every mailbox whose sign-in he manages, and the rights of the room decide who
 * sees and uses it. `address` is the sign-in name of the mailbox, given at `connect` (lower case,
 * unique in the tenant, never changed). `ownerId` names who created it. `generation` counts
 * successful sign-ins. `msTenant` and `signedInAs` (`oid` and account name) come from the drone
 * after the sign-in; `mailbox` is the id of the mail mailbox the drone fetches into. The token
 * never lies here: only the drone keeps it. Only the module writes connections (hook `checkWrite`).
 * Like every type of this module it cannot be frozen: the module could no longer sign it in,
 * disconnect or remove it.
 */
@ns("postzugang") @noFreeze @notClonable
export class Connection {
  /** No longer set (before 0.8.0); `setup` removes it. */
  owner?: Ref<PersonAccount, "postzugangConnections">;
  /** Account id of who created it, a plain string, so it does not keep the account from being deleted: readable for whoever reads the connection (Mail, the drone), also without the right to read accounts; set only by the module, it does not change. */
  @indexed ownerId!: string;
  @unique @indexed address!: string;
  /** `trennen` and `entfernen` are no longer set (before 0.5.0); see `ForgetToken`. */
  @indexed status!: Enum<"getrennt" | "anmeldung" | "verbunden" | "abgelaufen" | "fehler" | "trennen" | "entfernen">;
  statusBefore?: Enum<"getrennt" | "verbunden" | "abgelaufen" | "fehler">;
  statusAt!: DateTime;
  generation!: Int;
  msTenant?: string;
  signedInOid?: string;
  signedInAs?: string;
  lastError?: string;
  connectedAt?: DateTime;
  checkedAt?: DateTime;
  revokeHint?: boolean;
  label?: string;
  /** Id of the `mail:Mailbox` (a plain string: mail does not depend on this module). */
  mailbox?: string;
  /** Mails from this time on are fetched. */
  importSince?: DateTime;
  importState?: Enum<"aus" | "läuft" | "fertig" | "fehler">;
  importAt?: DateTime;
  /** Error of fetching (`class/code`), separate from `lastError` of the sign-in. */
  importError?: string;
  /** Somebody paused fetching for this connection (`pauseFetching`), since then; absent: the drone fetches. The token stays, so `resumeFetching` needs no new sign-in. */
  fetchPausedAt?: DateTime;
}

/**
 * Work for the drone on a connection: drop its token. Attached by `disconnect`, `remove` and by the
 * drone itself when the account is gone; `forgotten` takes it off (`then` = `keep`) or deletes the
 * connection (`delete`). The kernel counts failed attempts; after the last one the failure stands in
 * the failure list under "forget". Twenty attempts take about 14 hours, so a short outage of the
 * drone needs nobody.
 */
@ns("postzugang") @requires(Connection) @noFreeze @retries(20) @failureContext("forget")
export class ForgetToken {
  requestedAt!: DateTime;
  then!: Enum<"keep" | "delete">;
}

/**
 * Watches the fetching of a connection: `okAt` is when the drone last said that it is in order. It
 * stays as long as the connection. The schedule `checkFetching` reports a standstill of six hours
 * as a failure, under "fetch" in the failure list.
 */
@ns("postzugang") @requires(Connection) @noFreeze @retries(1) @failureContext("fetch")
export class FetchCheck {
  @indexed okAt!: DateTime;
}

/**
 * A sign-in asked for by a person who may write the connection; it lies in her own room, so only
 * she (and administrators and the drone) sees the code. The
 * drone starts a short sign-in process, writes the code (`userCode`, `codeKind`, `expiresAt`) and
 * reports the end. `codeKind` names a fixed link the view shows; no address comes from outside.
 */
@ns("postzugang") @noFreeze @notClonable
export class SignIn {
  connection!: Ref<Connection, "signIns">;
  /** Account id of who asked for it, a plain string. */
  @indexed requestedById?: string;
  /** No longer set (before 0.8.0); `setup` turns it into `requestedById`. */
  requestedBy?: Ref<PersonAccount, "postzugangSignIns">;
  @indexed status!: Enum<"wartet" | "angefordert" | "code" | "fertig" | "abgelaufen" | "abgelehnt" | "abgebrochen">;
  requestedAt!: DateTime;
  codeKind?: Enum<"ms-devicelogin">;
  userCode?: string;
  expiresAt?: DateTime;
  result?: string;
}

/**
 * Settings of the module in the tenant, one object, made on activation: the drone account whose
 * reports count (`drone`, set by an administrator with `setDrone`). `msTenant` is no longer used.
 */
@ns("postzugang") @noFreeze @notClonable
export class Config {
  @unique purpose!: string;
  drone?: Ref<DroneAccount, "postzugangDrone", "0..1">;
  msTenant?: string;
}

/**
 * Watches the drone as a whole, on the settings: a drone that is silent for six hours is one failure
 * and not one per connection. `contactAt`: its last word; `backAt`: when it came back after a
 * silence, from then on the connections are watched again. `checkedAfter`: where the next run of
 * `checkFetching` goes on, when the last one did not get through. `checkedAt`: about when it last
 * ran, to notice that the kernel itself was away.
 */
@ns("postzugang") @requires(Config) @noFreeze @retries(1) @failureContext("fetch")
export class DroneCheck {
  contactAt!: DateTime;
  backAt?: DateTime;
  checkedAfter?: string;
  checkedAt?: DateTime;
}
