import type { FilterDef, ProfileDef } from "@i3cm/lib";

/**
 * The way module of the depositing drone: it puts confirmed drafts into the drafts folder of a
 * mailbox reached over IMAP or DavMail. It brings no types and no code: the deposit itself
 * (`mail:Deposit`, `depositJob`, `deposited`, `draftsFolderFound`) stays in `mail`, and so does the
 * work room `mail-work/imap-proposal`, where `mail` puts every queued deposit of this way and every
 * mailbox the drone reaches.
 */
export const module = { name: "mail-imap-proposal", requires: ["base", "dms", "mail"], version: "0.1.0", minKernel: "0.12.8" };
export const rooms: string[] = [];

export const profiles: ProfileDef[] = [
  /**
   * For the depositing drone: reads mailboxes (their drafts folder) and works on the deposits in the
   * work room. It reads no mail, attachment or document: `depositJob` gives the message from the
   * deposit's own content. Assign it without a room, so that each right acts at the room it names.
   */
  { name: "depositor", assign: "account",
    selfService: "the depositing drone ends the work on a deposit it reported; that it then may no longer write it is intended", rights: [
    { sign: "+", art: ["read"], types: ["mail:Mailbox"], room: "mail" },
    { sign: "+", art: ["read"], types: ["mail:Mailbox"], room: "mail-private" },
    // write only for the write lock it takes a deposit by (`readyToDeposit`); `mail` refuses direct
    // changes, and `deposited` writes as the carrier of `mail`
    { sign: "+", art: ["read", "write"], types: ["mail:Deposit"], room: "mail-work/imap-proposal" },
    // the marker `mail` asks for before it takes a report
    { sign: "+", art: ["create"], types: ["mail:Report"], room: "mail-work/imap-proposal" } ] },
];

export const filters: Record<string, FilterDef> = {
  /** Deposits of this way whose wait after a `retry` is over: the drone takes them by lock and polls (it uses `now()`). */
  readyToDeposit: { type: "mail:Deposit", where: "@mail:readyToDeposit and way = 'mail-imap-proposal'" },
  /** Mailboxes whose drafts folder the drone still has to find. */
  mailboxesWithoutDraftsFolder: { type: "mail:Mailbox", where: "@mail:reachedOverImap and draftsFolderName.empty()" },
};
