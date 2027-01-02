import type { CarrierDef, FilterDef, HookDef, OperationDef, ProfileDef, ScheduleDef } from "@i3cm/lib";

/**
 * The module postzugang: connections to Microsoft 365 mailboxes in rooms, signed in by device code
 * through a drone (DavMail as its tool), which fetches the mails into `mail` and deposits drafts.
 * The token never lies in the kernel; the module holds the state, the drone holds the token. `mail` does not know this module: it reads a
 * connection as a plain object by id. Not mandatory.
 */
export const module = { name: "postzugang", requires: ["base", "dms", "mail", "tasks"], version: "0.14.0", minKernel: "0.13.0-beta.5" };
export const rooms: string[] = ["postzugang"];

export const profiles: ProfileDef[] = [
  /** A person at the own room in the module: reads the sign-ins (and older connections) there. The module assigns it at that room when it makes the room; nobody assigns it by hand. */
  { name: "owner", assign: "data", rights: [
    { sign: "+", art: ["read"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn"] } ] },
  /** Whoever connects mailboxes in a room, assigned at that room (it acts there and below): creates connections, reads and uses them through the operations. Assigned without a room it gives nothing. */
  { name: "connector", assign: "person", rights: [
    /** write marks who may use a connection (signIn, pauseFetching, resumeFetching, disconnect, remove); direct writes are still refused by the hook */
    { sign: "+", art: ["create", "read", "write"], types: ["postzugang:Connection"] },
    /** the kernel answers `may` on a room only for whoever can read it; the form lists the rooms */
    { sign: "+", art: ["read"], types: ["base:Room"] } ] },
  /** Administrators of the tenant: read all connections, sign-ins and the settings; set the drone with `setDrone`, remove connections with `remove` and `forceRemove`. Tenant administrators (`base:admin`) count as well. */
  { name: "admin", assign: "person", rights: [
    { sign: "+", art: ["read"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn", "postzugang:Config"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["postzugang:Connection"], room: "root" },
    /** the failure list: tokens the drone could not drop, a standstill of fetching; delete is the right to retry */
    { sign: "+", art: ["read", "delete"], types: ["postzugang:ForgetTokenFailure", "postzugang:FetchCheckFailure", "postzugang:DroneCheckFailure"], room: "root" },
    /** marks administrators for `setDrone`, `remove` and `forceRemove`; direct writes are still refused by the hook */
    { sign: "+", art: ["write"], types: ["postzugang:Config"], room: "postzugang" } ] },
  /** Looks after connections whose person has no active account any more: reads their task "sign in again" (`tasks:Task`) and the connections. The rights act in the whole tenant, so the profile also reads the tasks of other modules. */
  { name: "processOwner", assign: "person", rights: [
    { sign: "+", art: ["read"], types: ["postzugang:Connection"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["postzugang:Connection"], room: "root" },
    { sign: "+", art: ["read"], types: ["tasks:Task"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["tasks:Task"], room: "root" } ] },
  /** The drone: reads connections and sign-ins for its work and reconciliation; reports only through operations. */
  { name: "signer", assign: "account", rights: [
    { sign: "+", art: ["read"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn", "postzugang:Config"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["postzugang:Connection"], room: "root" },
    /** write to lock the work and to report failed attempts; direct writes are still refused by the hook */
    { sign: "+", art: ["read", "write"], types: ["postzugang:ForgetToken"], room: "postzugang" },
    { sign: "+", art: ["read", "write"], types: ["postzugang:ForgetToken"], room: "root" },
    /** a mailbox is created with its channel part; `mail:createConnectionMailbox` asks for both beside the connection. It is a real right: the token of the drone could make empty mailboxes too */
    { sign: "+", art: ["create"], types: ["mail:Mailbox", "dms:Channel"], room: "postzugang" },
    { sign: "+", art: ["create"], types: ["mail:Mailbox", "dms:Channel"], room: "root" },
    /** a view names only rooms whose object the reader reads, and mail takes the room of the connection from the view of the drone */
    { sign: "+", art: ["read"], types: ["base:Room"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["base:Room"], room: "root" } ] },
  /** The carrier: writes everything of the module, creates the rooms of persons, reads accounts. */
  { name: "keeper",
    selfService: "the carrier of the module writes its objects only through the operations, which check who asks", rights: [
    { sign: "+", art: ["read", "create", "write", "delete", "place", "remove"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn", "postzugang:Config"], room: "postzugang" },
    { sign: "+", art: ["read", "create", "write", "place", "remove"], types: ["base:Room"], room: "postzugang" },
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["postzugang:Connection", "postzugang:SignIn"], room: "root" },
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["postzugang:ForgetToken"], room: "postzugang" },
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["postzugang:ForgetToken"], room: "root" },
    /** a connection is deleted together with its open failures; the schedule reads whether one is open */
    { sign: "+", art: ["read", "delete"], types: ["postzugang:ForgetTokenFailure", "postzugang:FetchCheckFailure", "postzugang:DroneCheckFailure"], room: "postzugang" },
    { sign: "+", art: ["read", "delete"], types: ["postzugang:ForgetTokenFailure", "postzugang:FetchCheckFailure"], room: "root" },
    /** watches fetching; write is also the right to report a standstill */
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["postzugang:FetchCheck", "postzugang:DroneCheck"], room: "postzugang" },
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["postzugang:FetchCheck"], room: "root" },
    /** the task "sign in again" on a connection: attached and taken off with its status */
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["tasks:Task"], room: "postzugang" },
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["tasks:Task"], room: "root" },
    /** finds the assignment of a person at the own room; it assigns nothing itself */
    { sign: "+", art: ["read"], types: ["base:Assignment"], room: "postzugang" },
    /** `base:Registered` marks the rooms of modules, where no connection goes */
    { sign: "+", art: ["read"], types: ["base:Room", "base:Registered", "base:Carrier", "base:Account", "base:PersonAccount", "base:DroneAccount"], room: "root" } ] },
  /** The carrier `assigner`: gives a person the profile `owner` at the own room. Nobody hands on more than they hold, so it holds exactly the rights of `owner`. */
  { name: "granter",
    selfService: "only the carrier assigner holds this profile; the module assigns `owner` at the room of a person to that person, nothing else", rights: [
    { sign: "+", art: ["grant"], types: ["base:Assignment"], room: "postzugang" },
    { sign: "+", art: ["read"], types: ["postzugang:Space", "postzugang:Connection", "postzugang:SignIn"], room: "postzugang" } ] },
];

export const carriers: CarrierDef[] = [ { name: "system", profiles: ["keeper"] }, { name: "assigner", profiles: ["granter"] } ];

export const filters: Record<string, FilterDef> = {
  /** Sign-ins the drone has to work on. */
  signInsOpen: { type: "postzugang:SignIn", where: "status in ('wartet', 'angefordert', 'code') and _frozen = false" },
  /** Connections whose token the drone has to drop; it takes them with a lock by this filter, which leaves out failed work. */
  tokensToForget: { type: "postzugang:ForgetToken", where: "requestedAt.exists()" },
  /** Connections the drone works on: signed in with fetching on, or with a sign-in running. One whose fetching is paused is not among them. */
  connectionsAtWork: { type: "postzugang:Connection", where: "(status = 'anmeldung' or (status = 'verbunden' and not(fetchPausedAt.exists()))) and _frozen = false" },
  /** What `setup` left alone in closed rooms, for the schedule `finishSetup`: objects that still carry something from an earlier version. Named, because a query may not follow references. */
  connectionsToFinish: { type: "postzugang:Connection", where: "(not(importSince.exists()) or status in ('trennen', 'entfernen') or owner.exists()) and _frozen = false" },
  spacesToFinish: { type: "postzugang:Space", where: "owner.exists() and _frozen = false" },
  signInsToFinish: { type: "postzugang:SignIn", where: "requestedBy.exists() and _frozen = false" },
};

export const operations: OperationDef[] = [
  // persons
  { name: "connect", impersonates: ["system", "assigner"], humanOnly: true },
  { name: "signIn", impersonates: ["system", "assigner"], humanOnly: true },
  { name: "cancelSignIn", impersonates: ["system"] },
  { name: "pauseFetching", impersonates: ["system"] },
  { name: "resumeFetching", impersonates: ["system"] },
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
  { name: "alive", impersonates: ["system"] },
  // hooks, lifecycle, schedule
  { name: "checkWrite", impersonates: ["system"] },
  { name: "setup", impersonates: ["system", "assigner"], hookOnly: true },
  { name: "finishSetup", impersonates: ["system"] },
  { name: "expireSignIns", impersonates: ["system"] },
  { name: "deleteEndedSignIns", impersonates: ["system"] },
  { name: "checkTasks", impersonates: ["system"] },
  { name: "checkFetching", impersonates: ["system"] },
];

/** Only the carrier writes the objects of the module: every other write, link and unlink is refused, for every identity. The exception is the content of the task on a connection (`tasks:Task`). */
export const hooks: HookDef[] = [
  { type: "postzugang:Space", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:Space", on: "delete", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "delete", phase: "before", op: "checkWrite" },
  /** only the module attaches the task "sign in again" and takes it off */
  { type: "postzugang:Connection", on: "attach", phase: "before", op: "checkWrite" },
  { type: "postzugang:Connection", on: "detach", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:SignIn", on: "delete", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "create", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "update", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "delete", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "attach", phase: "before", op: "checkWrite" },
  { type: "postzugang:Config", on: "detach", phase: "before", op: "checkWrite" },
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
  /** What an update passed over because its room was closed is done once the room is open. */
  { op: "finishSetup", rrule: "FREQ=HOURLY;INTERVAL=1" },
  /** Tasks of expired connections stay open and with somebody who has an active account. */
  { op: "checkTasks", rrule: "FREQ=HOURLY;INTERVAL=1" },
  /** A standstill of fetching, or of the drone, goes into the failure list. */
  { op: "checkFetching", rrule: "FREQ=MINUTELY;INTERVAL=30" },
];
