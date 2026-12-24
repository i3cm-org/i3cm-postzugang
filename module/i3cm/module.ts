import type { CarrierDef, FilterDef, HookDef, OperationDef, ProfileDef, ScheduleDef } from "@i3cm/lib";

/**
 * The module postzugang: connections to Microsoft 365 mailboxes in rooms, signed in by device code
 * through a drone (DavMail as its tool), which fetches the mails into `mail` and deposits drafts.
 * The token never lies in the kernel; the module holds the state, the drone holds the token. `mail` does not know this module: it reads a
 * connection as a plain object by id. Not mandatory.
 */
export const module = { name: "postzugang", requires: ["base", "mail"], version: "0.2.0" };
export const rooms: string[] = ["postzugang"];

export const profiles: ProfileDef[] = [
  /** A person: reads her own room in the module (her connections and sign-ins). Writes only through operations. */
  { name: "owner", rights: [
    { sign: "+", art: ["read"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn"], room: "postzugang", when: "_room.roomSpace.owner = %me" } ] },
  /** Whoever connects mailboxes in a room (assigned at the room from kernel 0.12; until then in the whole tenant): creates connections, reads and uses them through the operations. */
  { name: "connector", rights: [
    /** write marks who may use a connection (signIn, disconnect, remove); direct writes are still refused by the hook */
    { sign: "+", art: ["create", "read", "write"], types: ["postzugang:Connection"], room: "root" },
    /** the kernel answers `may` on a room only for whoever can read it; the form lists the rooms */
    { sign: "+", art: ["read"], types: ["base:Room"], room: "root" } ] },
  /** Administrators of the tenant: read all connections, sign-ins and the settings; set the drone with `setDrone`, remove connections with `remove` and `forceRemove`. Tenant administrators (`base:admin`) count as well. */
  { name: "admin", rights: [
    { sign: "+", art: ["read"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn", "postzugang:Config"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["postzugang:Connection"], room: "root" },
    /** marks administrators for `setDrone`, `remove` and `forceRemove`; direct writes are still refused by the hook */
    { sign: "+", art: ["write"], types: ["postzugang:Config"], room: "postzugang" } ] },
  /** The drone: reads connections and sign-ins for its work and reconciliation; reports only through operations. */
  { name: "signer", rights: [
    { sign: "+", art: ["read"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn", "postzugang:Config"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["postzugang:Connection"], room: "root" } ] },
  /** The carrier: writes everything of the module, creates the rooms of persons, reads accounts. */
  { name: "keeper",
    selfService: "the carrier of the module writes its objects only through the operations, which check who asks", rights: [
    { sign: "+", art: ["read", "create", "write", "delete", "place", "remove"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn", "postzugang:Config"], room: "postzugang" },
    { sign: "+", art: ["read", "create", "write", "place", "remove"], types: ["base:Room"], room: "postzugang" },
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["postzugang:Connection", "postzugang:SignIn"], room: "root" },
    { sign: "+", art: ["read"], types: ["base:Room", "base:Carrier", "base:Account", "base:PersonAccount", "base:DroneAccount"], room: "root" } ] },
];

export const carriers: CarrierDef[] = [ { name: "system", profiles: ["keeper"] } ];

export const filters: Record<string, FilterDef> = {
  /** Sign-ins the drone has to work on. */
  signInsOpen: { type: "postzugang:SignIn", where: "status in ('wartet', 'angefordert', 'code')" },
  /** Connections whose token the drone has to drop. */
  connectionsToForget: { type: "postzugang:Connection", where: "status in ('trennen', 'entfernen')" },
};

export const operations: OperationDef[] = [
  // persons
  { name: "connect", impersonates: ["system"] },
  { name: "signIn", impersonates: ["system"] },
  { name: "cancelSignIn", impersonates: ["system"] },
  { name: "disconnect", impersonates: ["system"] },
  { name: "remove", impersonates: ["system"] },
  { name: "forceRemove", impersonates: ["system"] },
  // administrators
  { name: "setDrone", impersonates: ["system"] },
  // the drone
  { name: "signInStart", impersonates: ["system"] },
  { name: "signInCode", impersonates: ["system"] },
  { name: "signInDone", impersonates: ["system"] },
  { name: "signInFailed", impersonates: ["system"] },
  { name: "connectionState", impersonates: ["system"] },
  { name: "forgotten", impersonates: ["system"] },
  { name: "mailboxCreated", impersonates: ["system"] },
  { name: "importState", impersonates: ["system"] },
  // hooks, lifecycle, schedule
  { name: "checkWrite", impersonates: ["system"] },
  { name: "setup", impersonates: ["system"] },
  { name: "expireSignIns", impersonates: ["system"] },
  { name: "deleteEndedSignIns", impersonates: ["system"] },
];

/** Only the carrier writes the objects of the module: every other write, link and unlink is refused, for every identity. */
export const hooks: HookDef[] = [
  { type: "postzugang:Space", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "delete", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "delete", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "delete", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "delete", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "link", end: "owner", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "unlink", end: "owner", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "link", end: "room", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "unlink", end: "room", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "link", end: "owner", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "unlink", end: "owner", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "link", end: "connection", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "unlink", end: "connection", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "link", end: "requestedBy", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "unlink", end: "requestedBy", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "link", end: "drone", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "unlink", end: "drone", phase: "before", op: "checkWrite" },
  { on: "activate", op: "setup" },
  { on: "upgrade", op: "setup" },
];

export const schedules: ScheduleDef[] = [
  /** Sign-ins whose code ran out (also when the drone is gone) end as `abgelaufen`. */
  { op: "expireSignIns", rrule: "FREQ=MINUTELY;INTERVAL=5" },
  /** Ended sign-ins are deleted 30 days after they were asked for. */
  { op: "deleteEndedSignIns", rrule: "FREQ=HOURLY;INTERVAL=1" },
];
