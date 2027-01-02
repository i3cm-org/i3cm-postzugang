import { aspect } from "@i3cm/lib";

/**
 * The connections the person who looks may read (by the rights of their rooms), each with the
 * sign-ins the person may read (only the own ones: a sign-in lies in the room of whoever started it).
 */
export const connections = aspect("connections", {
  entry: { type: "postzugang:Connection", where: "generation >= 0" },
  nodes: {
    "postzugang:Connection": {
      attributes: { address: "address", label: "label", status: "status", connectedAt: "connectedAt", lastError: "lastError", revokeHint: "revokeHint", importSince: "importSince", importState: "importState", importAt: "importAt", importError: "importError", fetchPausedAt: "fetchPausedAt" },
      tabs: { signIns: { path: "signIns", columns: { status: "status", userCode: "userCode", expiresAt: "expiresAt", requestedAt: "requestedAt" } } },
      subNodes: { signIns: { path: "signIns" } },
    },
    "postzugang:SignIn": {
      attributes: { status: "status", codeKind: "codeKind", userCode: "userCode", expiresAt: "expiresAt", result: "result" },
    },
  },
});
