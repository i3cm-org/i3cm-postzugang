//! Operations of the postzugang module, written against a small `Host` trait so that they can be
//! tested without the kernel. The component (`postzugang-ops`) implements `Host` on the kernel's
//! connection.
//!
//! Persons call `connect`, `cancelSignIn`, `disconnect` and `remove`; administrators `remove`,
//! `forceRemove` and `setDrone`; the drone named in the settings reports with `signInStart`,
//! `signInCode`, `signInDone`, `signInFailed`, `connectionState` and `forgotten`. Every write goes
//! through the carrier `system`; the hook `checkWrite` refuses all other writes, links and unlinks
//! of the module's types. Errors are JSON strings made by `error`, with an HTTP `status`; errors of
//! the kernel are passed on unchanged.

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

pub const SPACE: &str = "postzugang:Space";
pub const CONNECTION: &str = "postzugang:Connection";
pub const SIGNIN: &str = "postzugang:SignIn";
pub const CONFIG: &str = "postzugang:Config";
pub const ROOM: &str = "base:Room";
pub const PERSON_ACCOUNT: &str = "base:PersonAccount";
pub const ACCOUNT: &str = "base:Account";
pub const DRONE_ACCOUNT: &str = "base:DroneAccount";
pub const ASSIGNMENT: &str = "base:Assignment";
pub const TASK: &str = "tasks:Task";
/// The work "drop the token" on a connection; the drone does it and reports `forgotten`.
pub const FORGET: &str = "postzugang:ForgetToken";
/// Stands for whoever looks after connections whose person has no active account any more.
pub const PROCESS_OWNER: &str = "postzugang:processOwner";
/// Marks the rooms and carriers a module declares.
pub const REGISTERED: &str = "base:Registered";
/// The profile a person holds at the own room; only `sync_owner` assigns it.
pub const OWNER_PROFILE: &str = "postzugang:owner";
pub const MODULE_ROOM: &str = "postzugang";
pub const SETTINGS: &str = "settings";

/// Sign-ins a person may start per hour.
pub const MAX_SIGNINS_PER_HOUR: usize = 5;
/// Longest validity of a device code the drone may report.
pub const MAX_CODE_MINUTES: i64 = 15;
/// Grace after `expiresAt` before the schedule ends a sign-in.
pub const EXPIRE_GRACE_MINUTES: i64 = 5;
/// A sign-in waiting or asking for its code longer than this ends as `abgelaufen`.
pub const MAX_PENDING_MINUTES: i64 = 30;
/// Days after `requestedAt` until the schedule deletes a sign-in that has ended.
pub const KEEP_ENDED_DAYS: i64 = 30;
/// Sign-ins deleted per run; the whole run has to fit the time limit of an operation.
pub const DELETE_PER_RUN: usize = 50;
/// Objects one section of `setup` works on; each section is an order of its own.
pub const SETUP_PER_SECTION: usize = 50;
/// Connections per section: an expired one costs several reads and the checks of `tasks`.
pub const CONNECTIONS_PER_SECTION: usize = 20;
/// Connections whose task the schedule `checkTasks` changes per run.
pub const TASKS_PER_RUN: usize = 20;
/// Pages of 100 connections `checkTasks` looks at per run; the run has to fit the time limit.
pub const TASK_PAGES: usize = 5;
/// Hours after which a token that is not dropped yet becomes a task for a person.
pub const FORGET_TASK_HOURS: i64 = 24;
/// Days a connection must have carried `ForgetToken` before `forceRemove`.
pub const FORCE_REMOVE_DAYS: i64 = 7;
/// Code kinds and the link the view shows for them; nothing else is accepted.
pub const CODE_KINDS: &[&str] = &["ms-devicelogin"];

/// What the operations need from the kernel. `get`, `may` and `me` act in the caller's identity;
/// the `_as_system` functions act as the carrier `system`, `order_as_assigner` as the carrier
/// `assigner`, the only one that may assign a profile.
pub trait Host {
    fn me(&self) -> Result<String, String>;
    fn is_system(&self) -> Result<bool, String>;
    fn may(&self, id: &str, art: &str) -> Result<bool, String>;
    fn rooms(&self) -> Result<Value, String>;
    fn get_as_system(&self, id: &str) -> Result<Value, String>;
    fn query_as_system(&self, type_: &str, filter: &Value) -> Result<Value, String>;
    fn ends_as_system(&self, id: &str, end: &str) -> Result<Vec<String>, String>;
    fn order_as_system(&self, ops: &Value) -> Result<Value, String>;
    fn order_as_assigner(&self, ops: &Value) -> Result<Value, String>;
    fn now(&self) -> DateTime<Utc>;
}

pub fn error(id: &str, description: &str, params: Value) -> String {
    error_status(id, description, params, 422)
}

pub fn error_status(id: &str, description: &str, mut params: Value, status: u16) -> String {
    let hint = params
        .as_object_mut()
        .and_then(|p| p.remove("hint"))
        .unwrap_or(Value::Null);
    let mut e =
        json!({ "error_id": id, "description": description, "params": params, "status": status });
    if !hint.is_null() {
        e["hint"] = hint;
    }
    e.to_string()
}

fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// The attributes of one type in an object view.
pub fn part<'a>(view: &'a Value, t: &str) -> Option<&'a serde_json::Map<String, Value>> {
    view.get("parts")?
        .as_array()?
        .iter()
        .find(|p| p.get("type").and_then(Value::as_str) == Some(t))?
        .get("attributes")?
        .as_object()
}

fn attr(view: &Value, t: &str, name: &str) -> Option<String> {
    part(view, t)?
        .get(name)
        .and_then(Value::as_str)
        .map(String::from)
}

fn attr_i64(view: &Value, t: &str, name: &str) -> i64 {
    part(view, t)
        .and_then(|p| p.get(name))
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

fn reference(view: &Value, end: &str) -> Option<String> {
    view.get("references")?
        .get(end)?
        .as_array()?
        .first()?
        .as_str()
        .map(String::from)
}

fn ids(found: &Value) -> Vec<String> {
    let list = match found {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    list.iter()
        .filter_map(|v| v.get("id").and_then(Value::as_str).map(String::from))
        .collect()
}

fn id_param(params: &Value) -> Result<String, String> {
    params
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or_else(|| {
            error(
                "pz.bad_params",
                "id is required",
                json!({ "param": "id", "hint": "give the id of the object" }),
            )
        })
}

/// One answer for "does not exist" and "not yours", so nothing is revealed.
fn not_found(id: &str) -> String {
    error_status(
        "pz.not_found",
        "no such object for you",
        json!({ "id": id, "hint": "check the id; you can act only on your own connections" }),
        404,
    )
}

fn get_typed(host: &dyn Host, id: &str, t: &str) -> Result<Value, String> {
    match host.get_as_system(id) {
        Ok(v)
            if part(&v, t).is_some() && v.get("deleted").and_then(Value::as_bool) != Some(true) =>
        {
            Ok(v)
        }
        _ => Err(not_found(id)),
    }
}

/// The caller as a person: account id, its view. Refuses agents and drones and deactivated accounts.
fn person(host: &dyn Host) -> Result<(String, Value), String> {
    let me = host.me()?;
    let view = host.get_as_system(&me).map_err(|_| {
        error_status(
            "pz.person_required",
            "only a person may do this",
            json!({ "hint": "sign in to i3cm as yourself" }),
            403,
        )
    })?;
    if part(&view, PERSON_ACCOUNT).is_none() {
        return Err(error_status(
            "pz.person_required",
            "only a person may do this",
            json!({ "hint": "sign in to i3cm as yourself" }),
            403,
        ));
    }
    if part(&view, ACCOUNT)
        .and_then(|p| p.get("deactivated"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Err(error_status(
            "pz.person_required",
            "the account is deactivated",
            json!({ "hint": "ask an administrator" }),
            403,
        ));
    }
    Ok((me, view))
}

fn config(host: &dyn Host) -> Result<Value, String> {
    let found = host.query_as_system(CONFIG, &json!({ "equals": { "purpose": SETTINGS } }))?;
    let id = ids(&found).into_iter().next().ok_or_else(|| {
        error_status(
            "pz.not_set_up",
            "the settings of the module are missing",
            json!({ "hint": "deactivate and activate the module again, or ask the operator" }),
            409,
        )
    })?;
    host.get_as_system(&id)
}

/// An administrator of the tenant: a person who can read the settings (profile `admin` or the keeper of the tenant).
fn is_admin(host: &dyn Host) -> Result<bool, String> {
    let cfg = config(host)?;
    let id = cfg
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    // a write right: readers such as the drone (`signer`) do not hold it; the hook
    // still refuses direct writes, so the right only marks who administers
    host.may(&id, "write@postzugang:Config")
}

/// The caller must be the drone named in the settings.
fn drone(host: &dyn Host) -> Result<Value, String> {
    let me = host.me()?;
    let cfg = config(host)?;
    if reference(&cfg, "drone").as_deref() != Some(me.as_str()) {
        return Err(error_status(
            "pz.not_the_drone",
            "only the drone named in the settings reports",
            json!({ "hint": "an administrator names the drone with setDrone" }),
            403,
        ));
    }
    Ok(cfg)
}

fn module_room(host: &dyn Host) -> Result<String, String> {
    host.rooms()?
        .get(MODULE_ROOM)
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| {
            error_status(
                "pz.not_set_up",
                "the module room is not known",
                json!({ "hint": "ask the operator" }),
                409,
            )
        })
}

fn status(view: &Value, t: &str) -> String {
    attr(view, t, "status").unwrap_or_default()
}

fn open_signin(s: &str) -> bool {
    matches!(s, "wartet" | "angefordert" | "code")
}

/// Ops that end the open sign-ins of a connection with `to`.
fn end_signins(
    host: &dyn Host,
    conn: &str,
    to: &str,
    result: Option<&str>,
) -> Result<Vec<Value>, String> {
    let mut ops = Vec::new();
    for si in host.ends_as_system(conn, "signIns")? {
        let v = host.get_as_system(&si)?;
        if open_signin(&status(&v, SIGNIN)) {
            let mut a = json!({ "status": to, "userCode": null });
            if let Some(r) = result {
                a["result"] = json!(r);
            }
            ops.push(json!({ "op": "update", "id": si, "types": { SIGNIN: a } }));
        }
    }
    Ok(ops)
}

/// Ops bound to the versions of the objects they were decided on (`expectVersions`): a concurrent
/// operation on the same connection or sign-in makes the order fail with `version.changed`
/// instead of the last writer winning.
pub fn guarded(ops: Vec<Value>, views: &[&Value]) -> Value {
    let mut ex = serde_json::Map::new();
    for v in views {
        if let (Some(id), Some(ver)) = (
            v.get("id").and_then(Value::as_str),
            v.get("_version").and_then(Value::as_i64),
        ) {
            ex.insert(id.to_string(), json!(ver));
        }
    }
    json!({ "ops": ops, "expectVersions": ex })
}

/// In these states only a new sign-in helps, and only a person can do it.
fn needs_sign_in(status: &str) -> bool {
    matches!(status, "abgelaufen" | "fehler")
}

/// The drone still has to drop the token of this connection.
fn forgetting(view: &Value) -> bool {
    part(view, FORGET).is_some()
}

/// What happens to the connection once the token is dropped.
const KEEP: &str = "keep";
const DELETE: &str = "delete";

/// Attaches the work "drop the token", or turns one that is there into a deletion. The connection is
/// `getrennt` at once: from then on `mail` refuses it.
fn forget_ops(view: &Value, id: &str, then: &str, now: &str) -> Vec<Value> {
    if forgetting(view) {
        return vec![json!({ "op": "update", "id": id, "types": { FORGET: { "then": then } } })];
    }
    vec![
        json!({ "op": "update", "id": id, "types": { CONNECTION: { "status": "getrennt", "statusAt": now } } }),
        json!({ "op": "attach", "id": id, "type": FORGET, "values": { "requestedAt": now, "then": then } }),
    ]
}

/// Has the drone kept the person waiting so long that she should act herself?
fn forget_overdue(host: &dyn Host, view: &Value) -> bool {
    attr(view, FORGET, "requestedAt")
        .and_then(|t| parse_ts(&t))
        .is_some_and(|t| host.now() - t >= Duration::hours(FORGET_TASK_HOURS))
}

fn deactivated(account: &Value) -> bool {
    part(account, ACCOUNT)
        .and_then(|p| p.get("deactivated"))
        .and_then(Value::as_bool)
        == Some(true)
}

/// Is it there and not a deactivated account? An assignee may also be a group.
fn not_deactivated(host: &dyn Host, id: &str) -> bool {
    host.get_as_system(id).is_ok_and(|v| !deactivated(&v))
}

/// Is this a person's account, there and active?
fn active(host: &dyn Host, account: &str) -> bool {
    host.get_as_system(account)
        .is_ok_and(|v| part(&v, PERSON_ACCOUNT).is_some() && !deactivated(&v))
}

/// The ends a task can be linked at. The kernel refuses to detach a type while one of them holds a
/// link, whoever made it.
const TASK_ENDS: [(&str, &str); 10] = [
    ("assignees", "tasks:Task.assignees"),
    ("editor", "tasks:Task.editor"),
    ("concerns", "tasks:Task.concerns"),
    ("escalateTo", "tasks:Task.escalateTo"),
    ("parent", "tasks:Task.parent"),
    ("subtasks", "tasks:Task.parent"),
    ("series", "tasks:Task.series"),
    ("occurrences", "tasks:Task.series"),
    ("current", "tasks:Task.current"),
    ("currentOf", "tasks:Task.current"),
];

/// Ends every link of the task at one end. The reference is named as well: a type of another module
/// on the connection may have an end of the same name.
fn unlink_all(id: &str, end: &str, reference: &str) -> Value {
    json!({ "op": "unlink", "id": id, "end": end, "reference": reference })
}

/// What others may write of the task on a connection. Not the rest: its subject and origin are the
/// module's, and a series would make tasks of its own beside the connection.
const TASK_WORK: [&str; 11] = [
    "status",
    "description",
    "waitingFor",
    "due",
    "dueDate",
    "deferredTo",
    "followUpAt",
    "plannedAt",
    "doneAt",
    "advancedAt",
    "escalatedAt",
];

/// What brings the task of a connection into order; empty when it is. It is "sign in again", or
/// "revoke the access at Microsoft" while the drone has not dropped the token. Without a task it is
/// attached; "sign in again" is opened again when it was closed by hand (revoking is done when the
/// person says so); one that has neither a role nor an active assignee any more gets a new
/// responsible.
fn task_ops(host: &dyn Host, view: &Value, id: &str) -> Result<Vec<Value>, String> {
    let revoke = forgetting(view);
    let owner = attr(view, CONNECTION, "ownerId")
        .or_else(|| reference(view, "owner"))
        .filter(|o| active(host, o));
    let assign =
        |o: &str| json!({ "op": "link", "reference": "tasks:Task.assignees", "from": id, "to": o });
    let role = if owner.is_none() {
        json!(PROCESS_OWNER)
    } else {
        Value::Null
    };
    let Some(task) = part(view, TASK) else {
        let address = attr(view, CONNECTION, "address").unwrap_or_default();
        // every attribute is written: the kernel brings back the values of an earlier task otherwise
        let mut ops = vec![json!({ "op": "attach", "id": id, "type": TASK, "values": {
            "subject": if revoke {
                format!("Postfach {address}: Zugriff bei Microsoft entziehen")
            } else {
                format!("Postfach {address}: neu anmelden")
            },
            "status": "open", "origin": "postzugang", "role": role,
            "description": null, "due": null, "dueDate": null, "deferredTo": null,
            "followUpAt": null, "plannedAt": null, "doneAt": null, "waitingFor": null,
            "recurrence": null, "advancedAt": null, "escalatedAt": null,
        } })];
        ops.extend(owner.as_deref().map(assign));
        return Ok(ops);
    };
    let text = |name: &str| task.get(name).and_then(Value::as_str).unwrap_or_default();
    let mut ops = Vec::new();
    let mut change = serde_json::Map::new();
    let closed = matches!(text("status"), "done" | "cancelled");
    if closed && revoke {
        return Ok(ops);
    }
    if closed {
        change.insert("status".into(), json!("open"));
    }
    if text("role").is_empty() {
        let assignees = host.ends_as_system(id, "assignees")?;
        // `tasks` refuses a role on a task in a tree or a series; an order that fails would keep the
        // others of the run waiting, so such a task stays as it is
        let mut bound = false;
        if owner.is_none() {
            for (end, _) in TASK_ENDS.iter().skip(4) {
                bound = bound || !host.ends_as_system(id, end)?.is_empty();
            }
        }
        if !bound && !assignees.iter().any(|a| not_deactivated(host, a)) {
            ops.push(unlink_all(id, "assignees", "tasks:Task.assignees"));
            match &owner {
                Some(o) => ops.push(assign(o)),
                None => {
                    change.insert("role".into(), role);
                }
            }
        }
    }
    if !change.is_empty() {
        ops.push(json!({ "op": "update", "id": id, "types": { TASK: change } }));
    }
    Ok(ops)
}

/// Takes the task off again: signed in, or nobody wants the connection any more.
fn task_done_ops(view: &Value, id: &str) -> Vec<Value> {
    if part(view, TASK).is_none() {
        return Vec::new();
    }
    TASK_ENDS
        .iter()
        .map(|(end, reference)| unlink_all(id, end, reference))
        .chain([json!({ "op": "detach", "id": id, "type": TASK })])
        .collect()
}

fn back_to_before(view: &Value) -> String {
    attr(view, CONNECTION, "statusBefore").unwrap_or_else(|| "getrennt".into())
}

// ---------------------------------------------------------------------------------------------
// persons

/// A mailbox address as DavMail takes it for LOGIN: lower case, one `@`, simple characters.
pub fn valid_address(a: &str) -> bool {
    let mut parts = a.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    a.len() <= 254
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && local
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._%+-".contains(c))
        && domain
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-".contains(c))
}

/// The person's own room for her sign-ins (code visible only to her): found, or made by `ops`.
fn space_room(host: &dyn Host, me: &str, ops: &mut Vec<Value>) -> Result<String, String> {
    match host
        .ends_as_system(me, "postzugangSpace")?
        .into_iter()
        .next()
    {
        Some(space) => {
            let v = host.get_as_system(&space)?;
            reference(&v, "room").ok_or_else(|| {
                error_status(
                    "pz.broken_space",
                    "the room of your sign-ins is missing",
                    json!({ "hint": "ask an administrator" }),
                    409,
                )
            })
        }
        None => {
            let parent = module_room(host)?;
            ops.push(json!({ "op": "create", "ref": "r", "room": parent, "types": { ROOM: { "name": "Postzugang" } } }));
            ops.push(json!({ "op": "create", "ref": "s", "room": "r", "types": { SPACE: {} } }));
            ops.push(json!({ "op": "link", "reference": "postzugang:Space.owner", "from": "s", "to": me }));
            ops.push(json!({ "op": "link", "reference": "postzugang:Space.room", "from": "s", "to": "r" }));
            Ok("r".into())
        }
    }
}

/// The rooms an object lies in, as the kernel's view lists them.
fn rooms_of(view: &Value) -> Vec<&str> {
    view.get("rooms")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// What `sync_owner` found or did.
#[derive(Debug, PartialEq, Eq)]
pub enum OwnerSync {
    Created,
    Present,
    /// the space has no owner or no room, or the account is deactivated
    Skipped,
}

/// Lets the owner of a space read what lies in its room: assigns `postzugang:owner` at the room,
/// once. The only place that writes an assignment; it never ends or changes one. `local` names the
/// assignment in the open order: the kernel keeps such names across the orders of an operation.
fn sync_owner(host: &dyn Host, space: &str, local: &str) -> Result<OwnerSync, String> {
    let v = host.get_as_system(space)?;
    let (Some(owner), Some(room)) = (reference(&v, "owner"), reference(&v, "room")) else {
        return Ok(OwnerSync::Skipped);
    };
    let account = host.get_as_system(&owner)?;
    if part(&account, ACCOUNT)
        .and_then(|p| p.get("deactivated"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Ok(OwnerSync::Skipped);
    }
    // the carrier reads assignments below the module's room only, so this list is short
    for id in host.ends_as_system(&owner, "assignments")? {
        let a = host.get_as_system(&id)?;
        // one limited by a mask or to the rooms the profile names is not the one meant here
        if attr(&a, ASSIGNMENT, "profile").as_deref() == Some(OWNER_PROFILE)
            && attr(&a, ASSIGNMENT, "mask").is_none_or(|m| m.is_empty())
            && rooms_of(&a).contains(&room.as_str())
        {
            return Ok(OwnerSync::Present);
        }
    }
    host.order_as_assigner(&json!([
        { "op": "create", "ref": local, "room": room, "types": { ASSIGNMENT: { "profile": OWNER_PROFILE } } },
        { "op": "link", "reference": "base:Assignment.holder", "from": local, "to": owner },
    ]))?;
    Ok(OwnerSync::Created)
}

/// The caller's own space after a sign-in was made; its owner has to be able to read the code.
fn sync_own_space(host: &dyn Host, me: &str) -> Result<(), String> {
    if let Some(space) = host
        .ends_as_system(me, "postzugangSpace")?
        .into_iter()
        .next()
    {
        sync_owner(host, &space, "assignment")?;
    }
    Ok(())
}

/// A connection does not go into a room a module declares, nor into the own room of someone else.
fn check_target_room(host: &dyn Host, me: &str, room: &str) -> Result<(), String> {
    let view = host.get_as_system(room)?;
    let foreign = match reference(&view, "roomSpace") {
        Some(space) => reference(&host.get_as_system(&space)?, "owner").as_deref() != Some(me),
        None => false,
    };
    if foreign || part(&view, REGISTERED).is_some() {
        return Err(error_status(
            "pz.bad_room",
            "a connection cannot lie in this room",
            json!({ "room": room, "hint": "choose a working room, not the room of a module or of another person" }),
            422,
        ));
    }
    Ok(())
}

/// At most a few sign-ins per person and hour; and a drone must be named.
fn sign_in_allowed(host: &dyn Host, me: &str) -> Result<(), String> {
    let now = host.now();
    let mut recent = 0;
    for si in host.ends_as_system(me, "postzugangSignIns")? {
        let v = host.get_as_system(&si)?;
        if attr(&v, SIGNIN, "requestedAt")
            .and_then(|t| parse_ts(&t))
            .is_some_and(|t| now - t < Duration::hours(1))
        {
            recent += 1;
        }
    }
    if recent >= MAX_SIGNINS_PER_HOUR {
        return Err(error_status(
            "pz.too_many_signins",
            "too many sign-ins in the last hour",
            json!({ "limit": MAX_SIGNINS_PER_HOUR, "hint": "wait an hour and try again" }),
            409,
        ));
    }
    // without a named drone nobody would ever show the code
    if reference(&config(host)?, "drone").is_none() {
        return Err(error_status(
            "pz.no_drone",
            "no drone is set up for the mail access",
            json!({ "hint": "ask an administrator to name the drone with setDrone" }),
            409,
        ));
    }
    Ok(())
}

/// Ops for a new sign-in of `me` on `conn` (local name or id), in the person's own room.
fn sign_in_ops(host: &dyn Host, me: &str, conn: &str, ops: &mut Vec<Value>) -> Result<(), String> {
    let room = space_room(host, me, ops)?;
    ops.push(json!({ "op": "create", "ref": "si", "room": room, "types": { SIGNIN: { "status": "wartet", "requestedAt": ts(host.now()) } } }));
    ops.push(json!({ "op": "link", "reference": "postzugang:SignIn.connection", "from": "si", "to": conn }));
    ops.push(json!({ "op": "link", "reference": "postzugang:SignIn.requestedBy", "from": "si", "to": me }));
    Ok(())
}

/// `connect {room, address, importSince, label?}`: a connection to the mailbox `address` in the
/// room `room`, for whoever may create connections there (the kernel answers by the rights of the
/// room). The address is the sign-in name of the mailbox; it need not be the caller's address. A
/// mailbox is connected at most once in the tenant. Adds a sign-in `wartet` in the caller's own
/// room. Returns `{connection, signIn}`.
pub fn connect(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let (me, _) = person(host)?;
    let room = params.get("room").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
        .ok_or_else(|| error("pz.bad_params", "room is required", json!({ "param": "room", "hint": "give the id of the room the connection goes into" })))?;
    let address = params
        .get("address")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !valid_address(&address) {
        return Err(error(
            "pz.bad_address",
            "the address is not a supported mailbox address",
            json!({ "param": "address", "hint": "give the sign-in name of the mailbox, for example name@example.org" }),
        ));
    }
    let since = params.get("importSince").and_then(Value::as_str).and_then(parse_ts)
        .ok_or_else(|| error("pz.bad_params", "importSince is required (RFC 3339)", json!({ "param": "importSince", "hint": "mails from this time on are fetched, for example 30 days ago" })))?;
    let now = host.now();
    if since > now {
        return Err(error(
            "pz.bad_params",
            "importSince lies in the future",
            json!({ "param": "importSince", "hint": "give a time in the past" }),
        ));
    }
    let label: Option<String> = params
        .get("label")
        .and_then(Value::as_str)
        .map(|l| {
            l.chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect::<String>()
        })
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty());
    if !host.may(room, "create@postzugang:Connection")? {
        return Err(error_status(
            "pz.not_allowed",
            "you may not create connections in this room",
            json!({ "room": room, "hint": "ask an administrator for the right to connect mailboxes in this room" }),
            403,
        ));
    }
    check_target_room(host, &me, room)?;
    sign_in_allowed(host, &me)?;
    let mut ops: Vec<Value> = Vec::new();
    let mut seen: Vec<Value> = Vec::new();
    // A connection that never got connected and whose sign-in ended does not keep the address:
    // a mistyped or foreign address must not stay reserved. It is removed in the same order.
    if let Some(old) =
        ids(&host.query_as_system(CONNECTION, &json!({ "equals": { "address": address } }))?)
            .into_iter()
            .next()
    {
        let v = host.get_as_system(&old)?;
        if attr_i64(&v, CONNECTION, "generation") != 0
            || status(&v, CONNECTION) != "getrennt"
            || forgetting(&v)
        {
            return Err(error_status(
                "pz.mailbox_connected",
                "this mailbox is already connected in the tenant",
                json!({ "hint": "ask who connected it to give you the rights to its room" }),
                409,
            ));
        }
        ops.extend(delete_connection_ops(host, &old)?);
        seen.push(v);
    }
    let mut attrs = json!({ "address": address, "ownerId": me, "status": "anmeldung", "statusBefore": "getrennt", "statusAt": ts(now), "generation": 0, "importSince": ts(since), "importState": "aus" });
    if let Some(l) = label {
        attrs["label"] = json!(l);
    }
    ops.push(json!({ "op": "create", "ref": "c", "room": room, "types": { CONNECTION: attrs } }));
    ops.push(
        json!({ "op": "link", "reference": "postzugang:Connection.owner", "from": "c", "to": me }),
    );
    sign_in_ops(host, &me, "c", &mut ops)?;
    let done = host.order_as_system(&guarded(ops, &seen.iter().collect::<Vec<_>>()))?;
    sync_own_space(host, &me)?;
    Ok(
        json!({ "connection": done.get("c").cloned().unwrap_or(Value::Null), "signIn": done.get("si").cloned().unwrap_or(Value::Null) }),
    )
}

/// `signIn {id}`: a new sign-in for an existing connection, by whoever may write it.
pub fn sign_in(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let (me, _) = person(host)?;
    let id = id_param(params)?;
    let v = writable_connection(host, &id)?;
    let st = status(&v, CONNECTION);
    if st == "anmeldung" {
        return Err(error_status(
            "pz.sign_in_running",
            "a sign-in for this mailbox is running",
            json!({ "connection": id, "hint": "enter the code shown, or cancel the sign-in" }),
            409,
        ));
    }
    if forgetting(&v) {
        return Err(error_status(
            "pz.busy",
            "the drone is still dropping the old token",
            json!({ "connection": id, "hint": "wait a minute and try again" }),
            409,
        ));
    }
    sign_in_allowed(host, &me)?;
    let mut ops = vec![
        json!({ "op": "update", "id": id, "types": { CONNECTION: { "status": "anmeldung", "statusBefore": st, "statusAt": ts(host.now()) } } }),
    ];
    sign_in_ops(host, &me, &id, &mut ops)?;
    let done = host.order_as_system(&guarded(ops, &[&v]))?;
    sync_own_space(host, &me)?;
    Ok(json!({ "connection": id, "signIn": done.get("si").cloned().unwrap_or(Value::Null) }))
}

/// `cancelSignIn {id}`: ends an open sign-in of the caller (`abgebrochen`); the connection goes back.
pub fn cancel_sign_in(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let (me, _) = person(host)?;
    let id = id_param(params)?;
    let si = get_typed(host, &id, SIGNIN)?;
    if reference(&si, "requestedBy").as_deref() != Some(me.as_str()) {
        return Err(not_found(&id));
    }
    if !open_signin(&status(&si, SIGNIN)) {
        return Ok(json!({ "signIn": id, "status": status(&si, SIGNIN) }));
    }
    let mut ops = vec![
        json!({ "op": "update", "id": id, "types": { SIGNIN: { "status": "abgebrochen", "userCode": null, "result": "{\"class\":\"user\",\"code\":\"pz.cancelled\"}" } } }),
    ];
    let mut seen = vec![si.clone()];
    if let Some(c) = reference(&si, "connection") {
        let cv = host.get_as_system(&c)?;
        if status(&cv, CONNECTION) == "anmeldung" {
            ops.push(json!({ "op": "update", "id": c, "types": { CONNECTION: { "status": back_to_before(&cv), "statusAt": ts(host.now()) } } }));
        }
        seen.push(cv);
    }
    host.order_as_system(&guarded(ops, &seen.iter().collect::<Vec<_>>()))?;
    Ok(json!({ "signIn": id, "status": "abgebrochen" }))
}

/// A connection the caller may write (the rights of its room); else "not found".
fn writable_connection(host: &dyn Host, id: &str) -> Result<Value, String> {
    let v = get_typed(host, id, CONNECTION)?;
    if !host.may(id, "write@postzugang:Connection")? {
        return Err(not_found(id));
    }
    Ok(v)
}

/// Ending a connection (disconnect, remove) is always open to whoever connected it, even without
/// write right on the room any more: the person must be able to get the token out of the drone.
fn endable_connection(host: &dyn Host, id: &str) -> Result<Value, String> {
    let v = get_typed(host, id, CONNECTION)?;
    if host.may(id, "write@postzugang:Connection")?
        || attr(&v, CONNECTION, "ownerId").is_some_and(|o| o == host.me().unwrap_or_default())
    {
        return Ok(v);
    }
    Err(not_found(id))
}

/// `disconnect {id}`: by whoever may write the connection or connected it; it is `getrennt` at once and carries `ForgetToken` until the drone has dropped the token.
pub fn disconnect(host: &dyn Host, params: &Value) -> Result<Value, String> {
    person(host)?;
    let id = id_param(params)?;
    let v = endable_connection(host, &id)?;
    if forgetting(&v) {
        return Ok(json!({ "connection": id, "status": "getrennt" }));
    }
    let mut ops = end_signins(
        host,
        &id,
        "abgebrochen",
        Some("{\"class\":\"user\",\"code\":\"pz.disconnected\"}"),
    )?;
    ops.extend(forget_ops(&v, &id, KEEP, &ts(host.now())));
    ops.extend(task_done_ops(&v, &id));
    host.order_as_system(&guarded(ops, &[&v]))?;
    Ok(json!({ "connection": id, "status": "getrennt" }))
}

/// `remove {id}`: by whoever may write the connection or connected it, or an administrator; the drone drops the token, then the module deletes the connection.
pub fn remove(host: &dyn Host, params: &Value) -> Result<Value, String> {
    person(host)?;
    let id = id_param(params)?;
    let v = match endable_connection(host, &id) {
        Ok(v) => v,
        Err(_) if is_admin(host)? => get_typed(host, &id, CONNECTION)?,
        Err(e) => return Err(e),
    };
    let done = json!({ "connection": id, "status": "getrennt", "removing": true });
    if attr(&v, FORGET, "then").as_deref() == Some(DELETE) {
        return Ok(done);
    }
    let mut ops = end_signins(
        host,
        &id,
        "abgebrochen",
        Some("{\"class\":\"user\",\"code\":\"pz.removed\"}"),
    )?;
    // a task "revoke the access" stays: the token is still there
    if !forgetting(&v) {
        ops.extend(task_done_ops(&v, &id));
    }
    ops.extend(forget_ops(&v, &id, DELETE, &ts(host.now())));
    host.order_as_system(&guarded(ops, &[&v]))?;
    Ok(done)
}

/// Deletes a connection with its sign-ins. The kernel deletes softly and keeps `@unique` values of
/// deleted objects, so the address is first overwritten with a tombstone: the person can connect
/// the same mailbox again later.
fn delete_connection_ops(host: &dyn Host, id: &str) -> Result<Vec<Value>, String> {
    let mut ops: Vec<Value> = host
        .ends_as_system(id, "signIns")?
        .into_iter()
        .map(|si| json!({ "op": "delete", "id": si }))
        .collect();
    ops.push(json!({ "op": "update", "id": id, "types": { CONNECTION: { "address": format!("entfernt:{id}") } } }));
    ops.push(json!({ "op": "delete", "id": id }));
    Ok(ops)
}

/// `forceRemove {id}`: an administrator deletes a connection that waited for the drone longer than 7 days.
pub fn force_remove(host: &dyn Host, params: &Value) -> Result<Value, String> {
    person(host)?;
    let id = id_param(params)?;
    if !is_admin(host)? {
        return Err(not_found(&id));
    }
    let v = get_typed(host, &id, CONNECTION)?;
    let since = attr(&v, FORGET, "requestedAt").and_then(|t| parse_ts(&t));
    let old = since.is_some_and(|t| host.now() - t >= Duration::days(FORCE_REMOVE_DAYS));
    if !old {
        return Err(error_status(
            "pz.not_stuck",
            "only a connection waiting for the drone for 7 days may be force-removed",
            json!({ "status": status(&v, CONNECTION), "hint": "use remove; the drone confirms within minutes" }),
            409,
        ));
    }
    let mut ops = task_done_ops(&v, &id);
    ops.extend(delete_connection_ops(host, &id)?);
    host.order_as_system(&guarded(ops, &[&v]))?;
    Ok(json!({ "connection": id, "deleted": true }))
}

/// `setDrone {account}`: an administrator names the drone account whose reports count.
pub fn set_drone(host: &dyn Host, params: &Value) -> Result<Value, String> {
    person(host)?;
    if !is_admin(host)? {
        return Err(error_status(
            "pz.admin_required",
            "only an administrator names the drone",
            json!({ "hint": "ask an administrator" }),
            403,
        ));
    }
    let account = params
        .get("account")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            error(
                "pz.bad_params",
                "account is required",
                json!({ "param": "account", "hint": "give the id of the drone account" }),
            )
        })?;
    let a = host
        .get_as_system(account)
        .map_err(|_| not_found(account))?;
    if part(&a, DRONE_ACCOUNT).is_none() {
        return Err(error(
            "pz.not_a_drone",
            "the account is no drone account",
            json!({ "account": account, "hint": "give the id of a drone account" }),
        ));
    }
    let cfg = config(host)?;
    let cid = cfg
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let ops = json!([
        { "op": "unlink", "id": cid, "end": "drone" },
        { "op": "link", "reference": "postzugang:Config.drone", "from": cid, "to": account },
    ]);
    host.order_as_system(&ops)?;
    Ok(json!({ "drone": account }))
}

// ---------------------------------------------------------------------------------------------
// the drone

fn signin_for_drone(host: &dyn Host, params: &Value) -> Result<(String, Value), String> {
    drone(host)?;
    let id = id_param(params)?;
    let si = get_typed(host, &id, SIGNIN)?;
    Ok((id, si))
}

fn wrong_state(id: &str, st: &str) -> String {
    error_status(
        "pz.wrong_state",
        "the sign-in is not in the state for this report",
        json!({ "id": id, "status": st, "hint": "drop the sign-in process and its token" }),
        409,
    )
}

/// `signInStart {id}`: the drone took a waiting sign-in (`wartet` → `angefordert`).
pub fn sign_in_start(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let (id, si) = signin_for_drone(host, params)?;
    let st = status(&si, SIGNIN);
    if st != "wartet" {
        return Err(wrong_state(&id, &st));
    }
    let c = reference(&si, "connection").ok_or_else(|| not_found(&id))?;
    let cv = host.get_as_system(&c)?;
    if status(&cv, CONNECTION) != "anmeldung" {
        return Err(wrong_state(&id, &status(&cv, CONNECTION)));
    }
    // für die Nachricht im Postfach: wer die Anmeldung ausgelöst hat (die Drohne liest keine Konten)
    let requester = reference(&si, "requestedBy").and_then(|a| host.get_as_system(&a).ok());
    let login = requester
        .as_ref()
        .and_then(|a| attr(a, ACCOUNT, "login"))
        .unwrap_or_default();
    let name = requester
        .as_ref()
        .and_then(|a| {
            attr(a, ACCOUNT, "name")
                .or_else(|| attr(a, PERSON_ACCOUNT, "name"))
                .or_else(|| attr(a, ACCOUNT, "displayName"))
        })
        .unwrap_or_default();
    let room_name = cv
        .get("room")
        .and_then(Value::as_str)
        .and_then(|r| host.get_as_system(r).ok())
        .and_then(|r| attr(&r, ROOM, "name"))
        .unwrap_or_default();
    host.order_as_system(&guarded(
        vec![json!({ "op": "update", "id": id, "types": { SIGNIN: { "status": "angefordert" } } })],
        &[&si, &cv],
    ))?;
    Ok(
        json!({ "signIn": id, "status": "angefordert", "connection": c, "address": attr(&cv, CONNECTION, "address"),
        "generation": attr_i64(&cv, CONNECTION, "generation"), "owner": attr(&cv, CONNECTION, "ownerId"), "login": login,
        "name": name, "roomName": room_name, "mailbox": attr(&cv, CONNECTION, "mailbox") }),
    )
}

fn valid_user_code(c: &str) -> bool {
    (4..=16).contains(&c.len())
        && c.chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '-')
}

/// `signInCode {id, codeKind, userCode, expiresAt}`: once, in `angefordert`. `expiresAt` is capped at now plus 15 minutes.
pub fn sign_in_code(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let (id, si) = signin_for_drone(host, params)?;
    let st = status(&si, SIGNIN);
    if st != "angefordert" {
        return Err(wrong_state(&id, &st));
    }
    let kind = params
        .get("codeKind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !CODE_KINDS.contains(&kind) {
        return Err(error(
            "pz.bad_code_kind",
            "unknown code kind",
            json!({ "codeKind": kind, "hint": "use ms-devicelogin" }),
        ));
    }
    let code = params
        .get("userCode")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !valid_user_code(code) {
        return Err(error(
            "pz.bad_user_code",
            "the code must have 4 to 16 characters A-Z, 0-9 or -",
            json!({ "hint": "report the code as Microsoft gave it" }),
        ));
    }
    let now = host.now();
    let cap = now + Duration::minutes(MAX_CODE_MINUTES);
    let expires = params
        .get("expiresAt")
        .and_then(Value::as_str)
        .and_then(parse_ts)
        .map(|t| t.min(cap))
        .unwrap_or(cap);
    if expires <= now {
        return Err(error(
            "pz.code_expired",
            "the code is already expired",
            json!({ "hint": "end the sign-in with signInFailed" }),
        ));
    }
    host.order_as_system(&guarded(vec![json!({ "op": "update", "id": id, "types": { SIGNIN: { "status": "code", "codeKind": kind, "userCode": code, "expiresAt": ts(expires) } } })], &[&si]))?;
    Ok(json!({ "signIn": id, "status": "code", "expiresAt": ts(expires) }))
}

/// `signInDone {id, msTenant, oid, account}`: the account signed in is the address of the
/// connection (any Microsoft directory); the connection becomes `verbunden` with a new
/// generation. Refused after the code ran out (`pz.wrong_state`): the drone then drops the token.
pub fn sign_in_done(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let (id, si) = signin_for_drone(host, params)?;
    let st = status(&si, SIGNIN);
    let now = host.now();
    let in_time = attr(&si, SIGNIN, "expiresAt")
        .and_then(|t| parse_ts(&t))
        .is_some_and(|t| now <= t);
    if st != "code" || !in_time {
        return Err(wrong_state(&id, &st));
    }
    let c = reference(&si, "connection").ok_or_else(|| not_found(&id))?;
    let cv = host.get_as_system(&c)?;
    if status(&cv, CONNECTION) != "anmeldung" {
        return Err(wrong_state(&id, &status(&cv, CONNECTION)));
    }
    let account = params
        .get("account")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let address = attr(&cv, CONNECTION, "address").unwrap_or_default();
    if account.is_empty() || account != address {
        return Err(error(
            "pz.account_mismatch",
            "the account signed in is not the address of the connection",
            json!({ "hint": "drop the token and end the sign-in with signInFailed" }),
        ));
    }
    let tenant = params
        .get("msTenant")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let oid = params
        .get("oid")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let guid = |s: &str| {
        s.len() == 36
            && s.chars().enumerate().all(|(i, c)| {
                if [8, 13, 18, 23].contains(&i) {
                    c == '-'
                } else {
                    c.is_ascii_hexdigit()
                }
            })
    };
    if !guid(&tenant)
        || oid.is_empty()
        || oid.len() > 64
        || !oid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(error(
            "pz.bad_params",
            "msTenant and oid are required",
            json!({ "hint": "report the claims of the sign-in" }),
        ));
    }
    // a connection stays with the account it was first connected to (directory and object id)
    if let (Some(t), Some(o)) = (
        attr(&cv, CONNECTION, "msTenant"),
        attr(&cv, CONNECTION, "signedInOid"),
    ) && (t != tenant || o != oid)
    {
        return Err(error(
            "pz.other_account",
            "another Microsoft account than the one first connected",
            json!({ "hint": "drop the token; a new account needs a new connection" }),
        ));
    }
    let mut ops = Vec::new();
    let generation = attr_i64(&cv, CONNECTION, "generation") + 1;
    ops.push(json!({ "op": "update", "id": c, "types": { CONNECTION: {
        "status": "verbunden", "statusAt": ts(now), "generation": generation, "msTenant": tenant,
        "signedInOid": oid, "signedInAs": account, "connectedAt": ts(now), "checkedAt": ts(now),
        "lastError": null, "revokeHint": false } } }));
    ops.push(json!({ "op": "update", "id": id, "types": { SIGNIN: { "status": "fertig", "userCode": null } } }));
    ops.extend(task_done_ops(&cv, &c));
    host.order_as_system(&guarded(ops, &[&si, &cv]))?;
    Ok(json!({ "connection": c, "status": "verbunden", "generation": generation }))
}

/// `signInFailed {id, status, error}`: `abgelaufen` or `abgelehnt` with `{class, code}`; the connection goes back.
pub fn sign_in_failed(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let (id, si) = signin_for_drone(host, params)?;
    let to = params
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(to, "abgelaufen" | "abgelehnt") {
        return Err(error(
            "pz.bad_params",
            "status must be abgelaufen or abgelehnt",
            json!({ "param": "status", "hint": "give abgelaufen or abgelehnt" }),
        ));
    }
    let st = status(&si, SIGNIN);
    if !open_signin(&st) {
        return Ok(json!({ "signIn": id, "status": st }));
    }
    let result = error_value(params);
    let mut ops = vec![
        json!({ "op": "update", "id": id, "types": { SIGNIN: { "status": to, "result": result, "userCode": null } } }),
    ];
    let mut seen = vec![si.clone()];
    if let Some(c) = reference(&si, "connection") {
        let cv = host.get_as_system(&c)?;
        if status(&cv, CONNECTION) == "anmeldung" {
            ops.push(json!({ "op": "update", "id": c, "types": { CONNECTION: { "status": back_to_before(&cv), "statusAt": ts(host.now()), "lastError": result } } }));
        }
        seen.push(cv);
    }
    host.order_as_system(&guarded(ops, &seen.iter().collect::<Vec<_>>()))?;
    Ok(json!({ "signIn": id, "status": to }))
}

/// `{class, code}` from `params.error`, as compact JSON, filtered (letters, digits, `.`, `_`, `-`; at most 64 each).
fn error_value(params: &Value) -> String {
    let clean = |s: &str| {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .take(64)
            .collect::<String>()
    };
    let e = params.get("error");
    let class = clean(
        e.and_then(|e| e.get("class"))
            .and_then(Value::as_str)
            .unwrap_or("drone"),
    );
    let code = clean(
        e.and_then(|e| e.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("pz.unknown"),
    );
    json!({ "class": class, "code": code }).to_string()
}

/// `connectionState {id, status?, error?}`: from `verbunden` to `abgelaufen`, `fehler` or `trennen`
/// (the account was deactivated, deleted or changed its address: it becomes `getrennt` and the token
/// is to be dropped); without `status` it only records
/// a successful use (`checkedAt`).
pub fn connection_state(host: &dyn Host, params: &Value) -> Result<Value, String> {
    drone(host)?;
    let id = id_param(params)?;
    let v = get_typed(host, &id, CONNECTION)?;
    let st = status(&v, CONNECTION);
    let now = ts(host.now());
    let to = params.get("status").and_then(Value::as_str);
    let ops = match to {
        None => {
            vec![json!({ "op": "update", "id": id, "types": { CONNECTION: { "checkedAt": now } } })]
        }
        Some(t @ ("abgelaufen" | "fehler" | "trennen")) => {
            if st != "verbunden" {
                return Ok(json!({ "connection": id, "status": st }));
            }
            let mut ops = vec![
                json!({ "op": "update", "id": id, "types": { CONNECTION: { "lastError": error_value(params) } } }),
            ];
            if t == "trennen" {
                ops.extend(forget_ops(&v, &id, KEEP, &now));
            } else {
                ops.push(json!({ "op": "update", "id": id, "types": { CONNECTION: { "status": t, "statusAt": now } } }));
            }
            if needs_sign_in(t) {
                ops.extend(task_ops(host, &v, &id)?);
            }
            ops
        }
        Some(_) => {
            return Err(error(
                "pz.bad_params",
                "status must be abgelaufen, fehler or trennen",
                json!({ "param": "status", "hint": "give abgelaufen, fehler or trennen, or leave it out" }),
            ));
        }
    };
    host.order_as_system(&guarded(ops, &[&v]))?;
    let now_is = match to {
        Some("trennen") => "getrennt",
        Some(t) => t,
        None => &st,
    };
    Ok(json!({ "connection": id, "status": now_is }))
}

/// `mailboxCreated {id, mailbox}`: the mail mailbox of the connection, as mail made it. Set once;
/// another id later is refused (the drone keeps the first).
pub fn mailbox_created(host: &dyn Host, params: &Value) -> Result<Value, String> {
    drone(host)?;
    let id = id_param(params)?;
    let mb = params
        .get("mailbox")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| {
            !m.is_empty()
                && m.len() <= 64
                && m.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .ok_or_else(|| {
            error(
                "pz.bad_params",
                "mailbox is required",
                json!({ "param": "mailbox", "hint": "give the id mail answered" }),
            )
        })?;
    let v = get_typed(host, &id, CONNECTION)?;
    match attr(&v, CONNECTION, "mailbox") {
        Some(m) if m == mb => Ok(json!({ "connection": id, "mailbox": mb })),
        Some(_) => Err(error_status(
            "pz.mailbox_differs",
            "the connection already has another mailbox",
            json!({ "hint": "keep the mailbox recorded first" }),
            409,
        )),
        None => {
            host.order_as_system(&guarded(
                vec![
                    json!({ "op": "update", "id": id, "types": { CONNECTION: { "mailbox": mb } } }),
                ],
                &[&v],
            ))?;
            Ok(json!({ "connection": id, "mailbox": mb }))
        }
    }
}

/// `importState {id, state, error?}`: how fetching goes (`läuft`, `fertig`, `fehler`).
pub fn import_state(host: &dyn Host, params: &Value) -> Result<Value, String> {
    drone(host)?;
    let id = id_param(params)?;
    let state = params
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(state, "läuft" | "fertig" | "fehler") {
        return Err(error(
            "pz.bad_params",
            "state must be läuft, fertig or fehler",
            json!({ "param": "state", "hint": "give läuft, fertig or fehler" }),
        ));
    }
    let v = get_typed(host, &id, CONNECTION)?;
    let mut a = json!({ "importState": state, "importAt": ts(host.now()) });
    a["importError"] = if state == "fehler" {
        json!(error_value(params))
    } else {
        Value::Null
    };
    host.order_as_system(&guarded(
        vec![json!({ "op": "update", "id": id, "types": { CONNECTION: a } })],
        &[&v],
    ))?;
    Ok(json!({ "connection": id, "importState": state }))
}

/// `forgotten {id}`: the drone dropped the token. Takes `ForgetToken` off, with the hint to revoke at
/// Microsoft, or deletes the connection with its sign-ins when it was to be removed.
pub fn forgotten(host: &dyn Host, params: &Value) -> Result<Value, String> {
    drone(host)?;
    let id = id_param(params)?;
    let v = get_typed(host, &id, CONNECTION)?;
    let Some(then) = attr(&v, FORGET, "then") else {
        return Err(error_status(
            "pz.wrong_state",
            "the connection is not being disconnected",
            json!({ "id": id, "status": status(&v, CONNECTION), "hint": "keep the token" }),
            409,
        ));
    };
    let mut ops = task_done_ops(&v, &id);
    if then == DELETE {
        ops.extend(delete_connection_ops(host, &id)?);
        host.order_as_system(&guarded(ops, &[&v]))?;
        return Ok(json!({ "connection": id, "deleted": true }));
    }
    ops.push(json!({ "op": "detach", "id": id, "type": FORGET }));
    ops.push(json!({ "op": "update", "id": id, "types": { CONNECTION: { "revokeHint": true } } }));
    host.order_as_system(&guarded(ops, &[&v]))?;
    Ok(json!({ "connection": id, "status": "getrennt" }))
}

// ---------------------------------------------------------------------------------------------
// hook, lifecycle, schedule

/// Hook `checkWrite` (phase `before`): only the carrier `system` writes, links and unlinks the
/// objects of the module; every other identity, also the keeper of the tenant, is refused. The task
/// on a connection is the exception: whoever may write `tasks:Task` there works on it, but only the
/// carrier attaches it and takes it off.
pub fn check_write(host: &dyn Host, params: &Value) -> Result<Value, String> {
    if host.is_system()? {
        return Ok(json!({}));
    }
    let of_tasks = |t: &str| t.starts_with("tasks:");
    let passes = match params.get("on").and_then(Value::as_str) {
        Some("update") => params
            .pointer("/op/types")
            .and_then(Value::as_object)
            .is_some_and(|t| {
                t.len() == 1
                    && t.get(TASK)
                        .and_then(Value::as_object)
                        .is_some_and(|a| a.keys().all(|k| TASK_WORK.contains(&k.as_str())))
            }),
        // types of other modules than `tasks` are none of our business
        Some("attach" | "detach") => params
            .get("typeName")
            .and_then(Value::as_str)
            .is_some_and(|t| !of_tasks(t) && !t.starts_with("postzugang:")),
        _ => false,
    };
    if passes {
        return Ok(json!({}));
    }
    // "discard" in the failure list would leave the token in the drone with nobody knowing
    if params.get("on").and_then(Value::as_str) == Some("detach")
        && params
            .get("typeName")
            .and_then(Value::as_str)
            .is_some_and(|t| t == FORGET)
    {
        return Err(error_status(
            "pz.token_not_dropped",
            "the drone has not dropped the token yet",
            json!({ "hint": "repair the drone and retry; after 7 days an administrator may use forceRemove" }),
            409,
        ));
    }
    Err(error_status(
        "pz.write_via_operations",
        "the objects of the mail access are written only through its operations",
        json!({ "type": params.get("type"), "on": params.get("on"), "hint": "use connect, disconnect or remove" }),
        403,
    ))
}

/// Lifecycle, schedules: only the carrier runs them.
fn system_only(host: &dyn Host) -> Result<(), String> {
    if host.is_system()? {
        Ok(())
    } else {
        Err(error_status(
            "pz.system_only",
            "only the module itself runs this",
            json!({ "hint": "this runs on a schedule" }),
            403,
        ))
    }
}

/// The connection stays expired until somebody signs in, also while a new sign-in is running.
fn expired(view: &Value) -> bool {
    match status(view, CONNECTION).as_str() {
        "anmeldung" => needs_sign_in(&back_to_before(view)),
        st => needs_sign_in(st),
    }
}

/// Brings a connection of an earlier version up to date.
fn take_over(host: &dyn Host, id: &str, now: &str) -> Result<(), String> {
    let v = host.get_as_system(id)?;
    let mut ops = Vec::new();
    if attr(&v, CONNECTION, "importSince").is_none() {
        ops.push(json!({ "op": "update", "id": id, "types": { CONNECTION: { "importSince": now, "importState": "aus" } } }));
    }
    match status(&v, CONNECTION).as_str() {
        // before 0.5 the two were states of their own
        old @ ("trennen" | "entfernen") => {
            let then = if old == "trennen" { KEEP } else { DELETE };
            let since = attr(&v, CONNECTION, "statusAt").unwrap_or_else(|| now.to_string());
            ops.extend(forget_ops(&v, id, then, &since));
        }
        _ if expired(&v) => ops.extend(task_ops(host, &v, id)?),
        _ => {}
    }
    if !ops.is_empty() {
        host.order_as_system(&guarded(ops, &[&v]))?;
    }
    Ok(())
}

/// Schedule `checkTasks`: puts the tasks of connections in order, at most `TASKS_PER_RUN` per run in
/// one order. First those whose token the drone has not dropped for a day, then the expired ones:
/// people leave and tasks are closed by hand after the connection expired.
pub fn check_tasks(host: &dyn Host, _params: &Value) -> Result<Value, String> {
    system_only(host)?;
    let mut ops = Vec::new();
    let mut views = Vec::new();
    let sources: [(&str, Option<&str>); 2] = [
        (FORGET, None),
        (
            CONNECTION,
            Some("status in ('abgelaufen', 'fehler', 'anmeldung')"),
        ),
    ];
    'sources: for (type_, condition) in sources {
        let mut after: Option<String> = None;
        for _ in 0..TASK_PAGES {
            let mut filter = json!({ "limit": 100 });
            if let Some(w) = condition {
                filter["where"] = json!(w);
            }
            if let Some(a) = &after {
                filter["after"] = json!(a);
            }
            let page = host.query_as_system(type_, &filter)?;
            for id in ids(&page) {
                let v = host.get_as_system(&id)?;
                let wanted = if forgetting(&v) {
                    type_ == FORGET && forget_overdue(host, &v)
                } else {
                    expired(&v)
                };
                if !wanted || v.get("frozen") == Some(&json!(true)) {
                    continue;
                }
                let mut more = task_ops(host, &v, &id)?;
                if more.is_empty() {
                    continue;
                }
                ops.append(&mut more);
                views.push(v);
                if views.len() == TASKS_PER_RUN {
                    break 'sources;
                }
            }
            after = page.get("next").and_then(Value::as_str).map(String::from);
            if after.is_none() {
                break;
            }
        }
    }
    if !ops.is_empty() {
        host.order_as_system(&guarded(ops, &views.iter().collect::<Vec<_>>()))?;
    }
    let changed: Vec<&Value> = views.iter().filter_map(|v| v.get("id")).collect();
    Ok(json!({ "changed": changed }))
}

/// Lifecycle `activate` and `upgrade`, in sections that may each run twice: gives connections from
/// before fetching their `importSince` (only mails from the update on), lets the owner of every
/// space read it (`sync_owner`), and makes the settings object once (found by `purpose`). Answers
/// `{more, state}` until it is through, then `{config, created, skipped}`: the assignments made and
/// the spaces left out.
pub fn setup(host: &dyn Host, params: &Value) -> Result<Value, String> {
    system_only(host)?;
    let state = params.get("state").cloned().unwrap_or(Value::Null);
    let spaces = state.get("phase").and_then(Value::as_str) == Some("spaces");
    let count = |k: &str| state.get(k).and_then(Value::as_u64).unwrap_or(0);
    let (mut created, mut skipped) = (count("created"), count("skipped"));

    let mut filter =
        json!({ "limit": if spaces { SETUP_PER_SECTION } else { CONNECTIONS_PER_SECTION } });
    if let Some(after) = state.get("after").and_then(Value::as_str) {
        filter["after"] = json!(after);
    }
    let page = host.query_as_system(if spaces { SPACE } else { CONNECTION }, &filter)?;
    let now = ts(host.now());
    for (i, id) in ids(&page).into_iter().enumerate() {
        if spaces {
            match sync_owner(host, &id, &format!("assignment{i}"))? {
                OwnerSync::Created => created += 1,
                OwnerSync::Skipped => skipped += 1,
                OwnerSync::Present => {}
            }
        } else {
            take_over(host, &id, &now)?;
        }
    }
    let next = page.get("next").and_then(Value::as_str);
    if next.is_some() || !spaces {
        let phase = if spaces || next.is_none() {
            "spaces"
        } else {
            "connections"
        };
        return Ok(
            json!({ "more": true, "state": { "phase": phase, "after": next, "created": created, "skipped": skipped } }),
        );
    }

    let found = ids(&host.query_as_system(CONFIG, &json!({ "equals": { "purpose": SETTINGS } }))?);
    let config = match found.into_iter().next() {
        Some(id) => json!(id),
        None => {
            let room = module_room(host)?;
            let done = host.order_as_system(&json!([{ "op": "create", "ref": "cfg", "room": room, "types": { CONFIG: { "purpose": SETTINGS } } }]))?;
            done.get("cfg").cloned().unwrap_or(Value::Null)
        }
    };
    Ok(json!({ "config": config, "created": created, "skipped": skipped }))
}

/// Schedule `expireSignIns`: ends sign-ins whose code ran out more than 5 minutes ago, and those
/// waiting or asking for a code longer than 30 minutes (the drone is gone); their connections go back.
pub fn expire_sign_ins(host: &dyn Host, _params: &Value) -> Result<Value, String> {
    system_only(host)?;
    let now = host.now();
    let mut ended = Vec::new();
    let mut skipped = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..20 {
        let mut filter =
            json!({ "where": "status in ('wartet', 'angefordert', 'code')", "limit": 100 });
        if let Some(a) = &after {
            filter["after"] = json!(a);
        }
        let page = host.query_as_system(SIGNIN, &filter)?;
        for id in ids(&page) {
            let si = host.get_as_system(&id)?;
            let st = status(&si, SIGNIN);
            let expired = match st.as_str() {
                "code" => attr(&si, SIGNIN, "expiresAt")
                    .and_then(|t| parse_ts(&t))
                    .is_none_or(|t| now - t > Duration::minutes(EXPIRE_GRACE_MINUTES)),
                _ => attr(&si, SIGNIN, "requestedAt")
                    .and_then(|t| parse_ts(&t))
                    .is_none_or(|t| now - t > Duration::minutes(MAX_PENDING_MINUTES)),
            };
            if !expired {
                continue;
            }
            let mut ops = vec![
                json!({ "op": "update", "id": id, "types": { SIGNIN: { "status": "abgelaufen", "userCode": null, "result": "{\"class\":\"time\",\"code\":\"pz.code_expired\"}" } } }),
            ];
            let mut seen = vec![si.clone()];
            if let Some(c) = reference(&si, "connection")
                && let Ok(cv) = host.get_as_system(&c)
            {
                if status(&cv, CONNECTION) == "anmeldung" {
                    ops.push(json!({ "op": "update", "id": c, "types": { CONNECTION: { "status": back_to_before(&cv), "statusAt": ts(now) } } }));
                }
                seen.push(cv);
            }
            // one broken sign-in must not stop the others
            match host.order_as_system(&guarded(ops, &seen.iter().collect::<Vec<_>>())) {
                Ok(_) => ended.push(id),
                Err(_) => skipped.push(id),
            }
        }
        after = page.get("next").and_then(Value::as_str).map(String::from);
        if after.is_none() {
            break;
        }
    }
    Ok(json!({ "expired": ended, "skipped": skipped }))
}

/// Schedule `deleteEndedSignIns`: deletes sign-ins that ended, 30 days after they were asked for;
/// at most `DELETE_PER_RUN` per run, in one order. It is a schedule of its own because a failed order
/// aborts the whole run: a sign-in that cannot be deleted (say, somebody holds a lock on it) holds up
/// the other deletions until it is free, but must not keep sign-ins from expiring.
pub fn delete_ended_sign_ins(host: &dyn Host, _params: &Value) -> Result<Value, String> {
    system_only(host)?;
    let filter = json!({
        "where": format!("status in ('fertig', 'abgelaufen', 'abgelehnt', 'abgebrochen') and requestedAt < now() - {KEEP_ENDED_DAYS} days"),
        "limit": DELETE_PER_RUN,
    });
    let mut views = Vec::new();
    for id in ids(&host.query_as_system(SIGNIN, &filter)?) {
        let si = host.get_as_system(&id)?;
        if may_be_deleted(&si, host.now()) {
            views.push((id, si));
        }
    }
    let deleted: Vec<&String> = views.iter().map(|(id, _)| id).collect();
    if !deleted.is_empty() {
        let ops = deleted
            .iter()
            .map(|id| json!({ "op": "delete", "id": id }))
            .collect();
        host.order_as_system(&guarded(
            ops,
            &views.iter().map(|(_, v)| v).collect::<Vec<_>>(),
        ))?;
    }
    Ok(json!({ "deleted": deleted }))
}

/// Old enough and not frozen (the kernel refuses to delete a frozen object).
pub fn may_be_deleted(sign_in: &Value, now: DateTime<Utc>) -> bool {
    sign_in.get("frozen") != Some(&json!(true))
        && attr(sign_in, SIGNIN, "requestedAt")
            .and_then(|t| parse_ts(&t))
            .is_some_and(|t| now - t > Duration::days(KEEP_ENDED_DAYS))
}

/// Dispatch by operation name.
pub fn run(host: &dyn Host, op: &str, params: &Value) -> Result<Value, String> {
    match op {
        "connect" => connect(host, params),
        "signIn" => sign_in(host, params),
        "cancelSignIn" => cancel_sign_in(host, params),
        "disconnect" => disconnect(host, params),
        "remove" => remove(host, params),
        "forceRemove" => force_remove(host, params),
        "setDrone" => set_drone(host, params),
        "signInStart" => sign_in_start(host, params),
        "signInCode" => sign_in_code(host, params),
        "signInDone" => sign_in_done(host, params),
        "signInFailed" => sign_in_failed(host, params),
        "connectionState" => connection_state(host, params),
        "forgotten" => forgotten(host, params),
        "mailboxCreated" => mailbox_created(host, params),
        "importState" => import_state(host, params),
        "checkWrite" => check_write(host, params),
        "setup" => setup(host, params),
        "expireSignIns" => expire_sign_ins(host, params),
        "deleteEndedSignIns" => delete_ended_sign_ins(host, params),
        "checkTasks" => check_tasks(host, params),
        other => Err(error(
            "pz.unknown_operation",
            "no such operation",
            json!({ "op": other, "hint": "see the module's README for its operations" }),
        )),
    }
}
