// Module code of "postzugang" for the UI frame: the form for `postzugang/connect` (room, address,
// fetch from, label) and small elements for the view "connections". The server checks everything
// (right at the room, address, date); this code only collects values and shows them as text.
import { I3cmElement, ApiError, el } from "@i3cm/ui";

type Room = { id: string; name: string };
const ROOM_LIMIT = 200;

/**
 * Rooms to offer: the rooms of type base:Room the person can read, without the rooms of the modules
 * and every room below them (spaces of persons, rooms of connection mailboxes), at any depth. Only a
 * choice: the server checks the right at the room. `cut` tells that the list was cut at the limit.
 */
async function rooms(api: I3cmElement["api"]): Promise<{ list: Room[]; cut: boolean; failed: boolean }> {
  let modules = new Set<string>();
  try {
    const map = (await (await api("/v1/rooms")).json()) as Record<string, unknown>;
    modules = new Set(Object.entries(map).filter(([k, v]) => k !== "root" && typeof v === "string").map(([, v]) => v as string));
  } catch {
    // no list of module rooms: offer all readable rooms
  }
  let ids: string[] = [];
  try {
    const list = (await (await api(`/v1/types/base:Room/objects?limit=${ROOM_LIMIT}`)).json()) as Array<Record<string, unknown>>;
    ids = (Array.isArray(list) ? list : []).map((o) => o.id).filter((id): id is string => typeof id === "string");
  } catch {
    return { list: [], cut: false, failed: true };
  }
  // name and containing room of each room, read in blocks of 20
  const info = new Map<string, { name: string; parent: string | null }>();
  for (let i = 0; i < ids.length; i += 20) {
    await Promise.all(ids.slice(i, i + 20).map(async (id) => {
      try {
        const o = (await (await api(`/v1/objects/${encodeURIComponent(id)}`)).json()) as Record<string, unknown>;
        const parts = (Array.isArray(o.parts) ? o.parts : []) as Array<{ type?: string; attributes?: Record<string, unknown> }>;
        // from kernel 0.13.0-beta.5 the name is in base:Structure, before in base:Room
        const nameIn = (t: string) => parts.find((p) => p.type === t)?.attributes?.name;
        const name = nameIn("base:Structure") ?? nameIn("base:Room");
        info.set(id, { name: typeof name === "string" && name ? name : id, parent: typeof o.room === "string" ? o.room : null });
      } catch {
        // not readable: not offered (the id can still be typed)
      }
    }));
  }
  const belowModule = (id: string): boolean => {
    let at: string | null = id;
    for (let depth = 0; at && depth < 32; depth++) {
      if (modules.has(at)) return true;
      at = info.get(at)?.parent ?? null;
    }
    return false;
  };
  const list = [...info.entries()].filter(([id]) => !belowModule(id)).map(([id, r]) => ({ id, name: r.name }));
  return { list: list.sort((a, b) => a.name.localeCompare(b.name)), cut: ids.length >= ROOM_LIMIT, failed: false };
}

/** The local calendar day n days ago, as YYYY-MM-DD (the input shows local days). */
function daysAgo(n: number): string {
  const d = new Date(Date.now() - n * 86400000);
  const p = (x: number) => String(x).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

const block = "display:grid;gap:0.25rem";

class Connect extends I3cmElement {
  private built = false;

  override update(): void {
    if (this.built || !this.api) return;
    this.built = true;
    const tx = (k: string, fb: string) => {
      const v = this.t(k);
      return v === k ? fb : v;
    };
    // not `required`: a typed room id is enough; submit checks that one of both is there
    const roomSel = el("select", { name: "room" }) as HTMLSelectElement;
    const roomId = el("input", { name: "roomId", type: "text", autocomplete: "off" }) as HTMLInputElement;
    const roomNote = el("div", { class: "hint" });
    const address = el("input", { name: "address", type: "email", required: true, autocomplete: "off" }) as HTMLInputElement;
    const since = el("input", { name: "importSince", type: "date", required: true, value: daysAgo(3) }) as HTMLInputElement;
    const label = el("input", { name: "label", type: "text", maxlength: 200 }) as HTMLInputElement;
    const out = el("div", { role: "status", "aria-live": "polite" });
    const button = el("button", { type: "submit", style: "justify-self:start" }, tx("postzugang-form-connect", "Connect")) as HTMLButtonElement;
    const form = el(
      "form",
      // one field per line; the frame has no form layout for pages
      { class: "postzugang-connect", style: "display:grid;gap:0.75rem;max-width:42rem" },
      el("p", {}, tx("postzugang-form-intro", "Connect a Microsoft 365 mailbox to a room. Everyone who may read the room sees the mails fetched from it.")),
      el("label", { style: block }, tx("postzugang-form-room", "Room"), roomSel),
      el("label", { style: block }, tx("postzugang-form-room-id", "or room id"), roomId),
      roomNote,
      el("label", { style: block }, tx("postzugang-form-address", "Mailbox address"), address),
      el("label", { style: block }, tx("postzugang-form-since", "Fetch mails from (start of the day, UTC)"), since),
      el("label", { style: block }, tx("postzugang-form-label", "Label (optional)"), label),
      el("p", {}, tx("postzugang-form-hint", "After connecting, open the view \"Connections\": the sign-in with its code is below the connection. Enter the code at Microsoft, with the account that may open this mailbox.")),
      button,
      out,
    ) as HTMLFormElement;
    form.addEventListener("submit", (ev) => {
      ev.preventDefault();
      void this.submit({ room: roomId.value.trim() || roomSel.value, address: address.value.trim(), since: since.value, label: label.value.trim() }, button, out, tx, () => {
        address.value = "";
        label.value = "";
        roomId.value = "";
      });
    });
    this.replaceChildren(form);
    roomSel.replaceChildren(el("option", { value: "" }, "…"));
    void rooms(this.api).then(({ list, cut, failed }) => {
      // no room preselected: the person chooses
      roomSel.replaceChildren(el("option", { value: "" }, tx("postzugang-form-room-choose", "Choose a room")), ...list.map((r) => el("option", { value: r.id }, r.name)));
      if (failed || list.length === 0) roomNote.textContent = tx("postzugang-form-rooms-none", "No room could be listed. Enter the id of the room.");
      else if (cut) roomNote.textContent = tx("postzugang-form-rooms-cut", "Not all rooms are listed. If yours is missing, enter its id.");
    });
  }

  private async submit(v: { room: string; address: string; since: string; label: string }, button: HTMLButtonElement, out: HTMLElement, tx: (k: string, fb: string) => string, clear: () => void): Promise<void> {
    if (!v.room || !v.address || !v.since) {
      out.replaceChildren(el("div", { class: "error" }, tx("postzugang-form-missing", "Room, address and date are required.")));
      return;
    }
    const params: Record<string, string> = { room: v.room, address: v.address, importSince: `${v.since}T00:00:00Z` };
    if (v.label) params.label = v.label;
    button.disabled = true;
    out.replaceChildren();
    try {
      const r = await this.api("/v1/modules/postzugang/ops/connect", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(params),
      });
      await r.json().catch(() => ({}));
      out.replaceChildren(el("div", {}, tx("postzugang-form-started", "Sign-in started. Open the view \"Connections\" for the code.")));
      clear();
    } catch (e) {
      const err = e instanceof ApiError ? e : null;
      out.replaceChildren(el("div", { class: "error" }, err?.error_id ? `${err.error_id}: ${err.description ?? ""}` : String(e)));
      if (err?.hint) out.append(el("div", { class: "error-hint" }, err.hint));
    } finally {
      button.disabled = false;
    }
  }
}

customElements.define("postzugang-connect", Connect);

/** The value of an attribute of the shown node (the frame gives the values in `context.attrs`). */
function attr(e: I3cmElement, key: string): string {
  const raw = (e.context?.attrs as Record<string, unknown> | undefined)?.[key];
  return raw === undefined || raw === null ? "" : String(raw);
}

/**
 * <postzugang-value key="status">: the value of an attribute of the shown node, in words: the text
 * postzugang-<Type>-<key>-<value> (umlauts of the value written as ae, oe, ue, ss, since keys are
 * ASCII), else the value itself.
 */
class Value extends I3cmElement {
  override update(): void {
    const key = this.getAttribute("key") ?? "";
    const value = attr(this, key);
    if (!value) {
      this.textContent = "";
      return;
    }
    const type = String(this.context?.type ?? "").split(":")[1] ?? "";
    const ascii = value.replace(/ä/g, "ae").replace(/ö/g, "oe").replace(/ü/g, "ue").replace(/Ä/g, "Ae").replace(/Ö/g, "Oe").replace(/Ü/g, "Ue").replace(/ß/g, "ss");
    const k = `postzugang-${type}-${key}-${ascii}`;
    const text = this.t(k);
    this.textContent = text === k ? value : text;
  }
}

customElements.define("postzugang-value", Value);

/**
 * <postzugang-when status="code wartet">…</postzugang-when>: shows its content only while the
 * attribute `status` of the shown node has one of the listed values (a finished sign-in shows no
 * code, no link and no cancel). With `filled="key"` or `empty="key"` instead of or beside `status`:
 * only while that attribute has a value, or has none.
 */
class When extends I3cmElement {
  override update(): void {
    const status = this.getAttribute("status");
    const filled = this.getAttribute("filled");
    const empty = this.getAttribute("empty");
    this.hidden =
      (status === null && !filled && !empty) ||
      (status !== null && !status.split(/\s+/).filter(Boolean).includes(attr(this, "status"))) ||
      (!!filled && !attr(this, filled)) ||
      (!!empty && !!attr(this, empty));
  }
}

customElements.define("postzugang-when", When);

/**
 * <postzugang-refresh status="wartet angefordert code">: while the shown node has one of these
 * states, the frame shows the node again every 5 seconds (the frame does not poll by itself), at
 * most for 20 minutes. The code then appears without a click, and "done" shows as soon as the
 * drone reports it.
 */
class Refresh extends I3cmElement {
  private timer: ReturnType<typeof setTimeout> | null = null;
  private static started = new Map<string, number>();

  override update(): void {
    this.stop();
    const wanted = (this.getAttribute("status") ?? "").split(/\s+/).filter(Boolean);
    const id = String(this.context?.id ?? "");
    if (id && wanted.includes(attr(this, "status"))) this.again(id);
  }

  protected again(id: string, key = id): void {
    const first = Refresh.started.get(key) ?? Date.now();
    Refresh.started.set(key, first);
    if (Date.now() - first > 20 * 60 * 1000) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      // only if the node is still shown
      if (this.isConnected) this.changed({ refresh: id });
    }, 5000);
  }

  disconnectedCallback(): void {
    this.stop();
  }

  protected stop(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }
}

customElements.define("postzugang-refresh", Refresh);

/**
 * <postzugang-forgetting>…</postzugang-forgetting>: shows its content while the drone still has to
 * drop the token of the shown connection (`revokeHint` is false until then and true afterwards), and
 * shows the node again meanwhile, with the limits of <postzugang-refresh>.
 */
class Forgetting extends Refresh {
  override update(): void {
    this.stop();
    const id = String(this.context?.id ?? "");
    this.hidden = !id || attr(this, "status") !== "getrennt" || attr(this, "revokeHint") !== "false";
    // counted apart from a sign-in shown before
    if (!this.hidden) this.again(id, `forget ${id}`);
  }
}

customElements.define("postzugang-forgetting", Forgetting);
