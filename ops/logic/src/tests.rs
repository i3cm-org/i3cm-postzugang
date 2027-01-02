//! Tests against a small kernel in memory: objects with parts and references, the order
//! operations the module uses (create, update, link, unlink, delete), one identity at a time.

use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Clone, Default)]
struct Obj {
    room: String,
    parts: BTreeMap<String, serde_json::Map<String, Value>>,
    refs: Vec<(String, String, String)>, // (reference "ns:Type.end", from, to)
    version: i64,
    frozen: bool,
    /// a second room, added by a placement rule; the view names it first
    tray: Option<String>,
}
/// a hook that runs once before the next order is checked
type BeforeOrder = Box<dyn FnOnce(&Mock)>;

struct Mock {
    objs: RefCell<BTreeMap<String, Obj>>,
    /// runs once just before the next order is checked: a concurrent writer
    before_order: RefCell<Option<BeforeOrder>>,
    me: RefCell<String>,
    now: RefCell<DateTime<Utc>>,
    next: RefCell<u32>,
    admins: Vec<String>,
    /// (person, room): may create and write connections in the room
    connectors: RefCell<Vec<(String, String)>>,
    /// assignments made, each as the operations of its order
    assigned: RefCell<Vec<Value>>,
    /// failed attempts reported, as (object, request)
    failed: RefCell<Vec<(String, Value)>>,
    /// objects somebody else holds a lock on, for `fail`
    held: RefCell<Vec<String>>,
    /// milliseconds an order takes: a busy host
    slow: RefCell<i64>,
    /// milliseconds each read of an object takes
    slow_read: RefCell<i64>,
    /// rooms protected against writing
    closed: RefCell<Vec<String>>,
}

/// Reverse end names of the references the module uses.
fn reverse(reference: &str) -> &'static str {
    match reference {
        "postzugang:Space.owner" => "postzugangSpace",
        "postzugang:Space.room" => "roomSpace",
        "postzugang:Connection.owner" => "postzugangConnections",
        "postzugang:SignIn.connection" => "signIns",
        "postzugang:SignIn.requestedBy" => "postzugangSignIns",
        "postzugang:Config.drone" => "postzugangDrone",
        "base:Assignment.holder" => "assignments",
        _ => reverse_end(reference),
    }
}

/// The other end of the references between tasks.
fn reverse_end(reference: &str) -> &'static str {
    match reference {
        "tasks:Task.parent" => "subtasks",
        "tasks:Task.series" => "occurrences",
        "tasks:Task.current" => "currentOf",
        _ => "?",
    }
}

impl Mock {
    fn new() -> Mock {
        let m = Mock {
            objs: RefCell::new(BTreeMap::new()),
            before_order: RefCell::new(None),
            me: RefCell::new(String::new()),
            now: RefCell::new(parse_ts("2026-12-04T10:00:00Z").unwrap()),
            next: RefCell::new(0),
            admins: vec!["admin".into()],
            connectors: RefCell::new(Vec::new()),
            assigned: RefCell::new(Vec::new()),
            failed: RefCell::new(Vec::new()),
            held: RefCell::new(Vec::new()),
            slow: RefCell::new(0),
            slow_read: RefCell::new(0),
            closed: RefCell::new(Vec::new()),
        };
        m.put("r1", "root", ROOM, json!({ "name": "Buchhaltung" }));
        m.put("r2", "root", ROOM, json!({ "name": "Verein" }));
        m.put("modroom", "root", ROOM, json!({ "name": "postzugang" }));
        m.put("cfg", "modroom", CONFIG, json!({ "purpose": SETTINGS }));
        m.put("drone", "root", DRONE_ACCOUNT, json!({}));
        m.put("admin", "root", PERSON_ACCOUNT, json!({}));
        m.attach(
            "admin",
            ACCOUNT,
            json!({ "login": "admin", "email": "admin@firma.de" }),
        );
        m.objs.borrow_mut().get_mut("cfg").unwrap().refs.push((
            "postzugang:Config.drone".into(),
            "cfg".into(),
            "drone".into(),
        ));
        m
    }
    fn put(&self, id: &str, room: &str, t: &str, attrs: Value) {
        let mut o = Obj {
            room: room.into(),
            ..Default::default()
        };
        o.parts
            .insert(t.into(), attrs.as_object().cloned().unwrap_or_default());
        self.objs.borrow_mut().insert(id.into(), o);
    }
    fn attach(&self, id: &str, t: &str, attrs: Value) {
        self.objs
            .borrow_mut()
            .get_mut(id)
            .unwrap()
            .parts
            .insert(t.into(), attrs.as_object().cloned().unwrap());
    }
    fn person(&self, id: &str, email: &str) {
        self.put(id, "root", PERSON_ACCOUNT, json!({}));
        self.attach(id, ACCOUNT, json!({ "login": id, "email": email }));
    }
    fn allow(&self, who: &str, room: &str) {
        self.connectors.borrow_mut().push((who.into(), room.into()));
    }
    fn close(&self, room: &str) {
        self.closed.borrow_mut().push(room.into());
    }
    fn is_closed(&self, id: &str) -> bool {
        let closed = self.closed.borrow();
        let objs = self.objs.borrow();
        objs.get(id).is_some_and(|o| closed.contains(&o.room)) || closed.iter().any(|r| r == id)
    }
    fn as_(&self, who: &str) -> &Self {
        *self.me.borrow_mut() = who.into();
        self
    }
    fn later(&self, minutes: i64) {
        let t = *self.now.borrow() + Duration::minutes(minutes);
        *self.now.borrow_mut() = t;
    }
    fn a(&self, id: &str, t: &str, name: &str) -> Value {
        self.objs
            .borrow()
            .get(id)
            .and_then(|o| o.parts.get(t))
            .and_then(|p| p.get(name))
            .cloned()
            .unwrap_or(Value::Null)
    }
    fn count(&self, t: &str) -> usize {
        self.objs
            .borrow()
            .values()
            .filter(|o| o.parts.contains_key(t))
            .count()
    }
    fn view(&self, id: &str) -> Option<Value> {
        let objs = self.objs.borrow();
        let o = objs.get(id)?;
        let parts: Vec<Value> = o
            .parts
            .iter()
            .map(|(t, a)| json!({ "type": t, "attributes": a }))
            .collect();
        let mut refs: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for other in objs.values() {
            for (r, from, to) in &other.refs {
                let end = r.rsplit('.').next().unwrap().to_string();
                if from == id {
                    refs.entry(end).or_default().push(to.clone());
                }
                if to == id {
                    refs.entry(reverse(r).into())
                        .or_default()
                        .push(from.clone());
                }
            }
        }
        let mut v = json!({ "id": id, "room": o.room, "rooms": [o.room], "parts": parts, "references": refs, "_version": o.version, "frozen": o.frozen });
        if self.closed.borrow().iter().any(|r| *r == o.room || r == id) {
            v["protectedBy"] = json!(if self.closed.borrow().contains(&o.room) {
                &o.room
            } else {
                id
            });
        }
        if let Some(t) = &o.tray {
            v["room"] = json!(t);
            v["rooms"] = json!([t, o.room]);
            v["placements"] =
                json!([{ "room": t, "origin": "rule" }, { "room": o.room, "origin": "own" }]);
        }
        Some(v)
    }
}

impl Host for Mock {
    fn me(&self) -> Result<String, String> {
        Ok(self.me.borrow().clone())
    }
    fn is_system(&self) -> Result<bool, String> {
        Ok(*self.me.borrow() == "system")
    }
    fn may(&self, id: &str, art: &str) -> Result<bool, String> {
        let me = self.me.borrow().clone();
        if id == "cfg" {
            return Ok(
                (art.starts_with("read") || art.starts_with("write")) && self.admins.contains(&me)
            );
        }
        let c = self.connectors.borrow();
        if !art.starts_with("read") && self.is_closed(id) {
            return Ok(false);
        }
        match art {
            "read@postzugang:Connection" => {
                let room = self.objs.borrow().get(id).map(|o| o.room.clone());
                Ok(c.iter().any(|(w, r)| *w == me && Some(r) == room.as_ref()))
            }
            "read@base:Room" | "create@postzugang:Connection" => {
                Ok(c.iter().any(|(w, r)| *w == me && r == id))
            }
            "write@postzugang:Connection" => {
                let room = self
                    .objs
                    .borrow()
                    .get(id)
                    .map(|o| o.room.clone())
                    .unwrap_or_default();
                Ok(c.iter().any(|(w, r)| *w == me && *r == room))
            }
            _ => Ok(false),
        }
    }
    fn may_as_system(&self, id: &str, art: &str) -> Result<bool, String> {
        assert!(
            art.starts_with("write@postzugang:") || art == "delete@postzugang:SignIn",
            "{art}"
        );
        Ok(!self.is_closed(id))
    }
    fn rooms(&self) -> Result<Value, String> {
        Ok(json!({ "postzugang": "modroom" }))
    }
    fn get_as_system(&self, id: &str) -> Result<Value, String> {
        let took = Duration::milliseconds(*self.slow_read.borrow());
        *self.now.borrow_mut() += took;
        self.view(id)
            .ok_or_else(|| error_status("object.not_found", "no", json!({}), 404))
    }
    fn query_as_system(&self, t: &str, filter: &Value) -> Result<Value, String> {
        let objs = self.objs.borrow();
        let mut out = Vec::new();
        for (id, o) in objs.iter() {
            let Some(p) = o.parts.get(t) else { continue };
            if let Some(eq) = filter.get("equals").and_then(Value::as_object)
                && !eq.iter().all(|(k, v)| p.get(k) == Some(v))
            {
                continue;
            }
            if filter.get("where").and_then(Value::as_str) == Some("email.exists()")
                && p.get("email")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
            {
                continue;
            }
            if let Some(w) = filter.get("where").and_then(Value::as_str) {
                if (w.contains("_frozen = false") || w.ends_with("ToFinish")) && o.frozen {
                    continue;
                }
                // the kernel refuses a path over a reference in a free query
                assert!(!w.contains("owner") && !w.contains("requestedBy."), "{w}");
                let allowed: Vec<&str> = w.split('\'').skip(1).step_by(2).collect();
                if w.starts_with("status in")
                    && !allowed.contains(&p.get("status").and_then(Value::as_str).unwrap_or(""))
                {
                    continue;
                }
            }
            if let Some(w) = filter.get("where").and_then(Value::as_str)
                && w.starts_with("okAt")
            {
                assert_eq!(w, "okAt <= now() - 6 hours");
                let at = p.get("okAt").and_then(Value::as_str).and_then(parse_ts);
                if at.is_none_or(|t| *self.now.borrow() - t < Duration::hours(6)) {
                    continue;
                }
            }
            if let Some(w) = filter.get("where").and_then(Value::as_str)
                && w.starts_with("requestedById")
            {
                let who = w.split('\'').nth(1).unwrap();
                assert_eq!(
                    w,
                    format!("requestedById = '{who}' and requestedAt > now() - 1 hours")
                );
                let at = p
                    .get("requestedAt")
                    .and_then(Value::as_str)
                    .and_then(parse_ts);
                if p.get("requestedById") != Some(&json!(who))
                    || at.is_none_or(|t| *self.now.borrow() - t >= Duration::hours(1))
                {
                    continue;
                }
            }
            out.push(json!({ "id": id }));
        }
        // the kernel pages when `where`, `after` or `limit` is given, by id
        Ok(
            if filter.get("where").is_some() || filter.get("limit").is_some() {
                let after = filter.get("after").and_then(Value::as_str).unwrap_or("");
                out.retain(|o| o["id"].as_str().unwrap() > after);
                let limit = filter.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                let next = (out.len() > limit).then(|| out[limit - 1]["id"].clone());
                out.truncate(limit);
                json!({ "items": out, "next": next })
            } else {
                Value::Array(out)
            },
        )
    }
    fn ends_as_system(&self, id: &str, end: &str) -> Result<Vec<String>, String> {
        let v = self.view(id).unwrap_or(Value::Null);
        Ok(v.get("references")
            .and_then(|r| r.get(end))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default())
    }
    fn order_as_system(&self, order: &Value) -> Result<Value, String> {
        let ops = order.get("ops").unwrap_or(order);
        let took = Duration::milliseconds(*self.slow.borrow());
        *self.now.borrow_mut() += took;
        let hook = self.before_order.borrow_mut().take();
        if let Some(hook) = hook {
            hook(self);
        }
        if let Some(ex) = order.get("expectVersions").and_then(Value::as_object) {
            for (id, v) in ex {
                if self.objs.borrow().get(id).map(|o| o.version) != v.as_i64() {
                    return Err(error_status(
                        "version.changed",
                        "changed",
                        json!({ "id": id }),
                        409,
                    ));
                }
            }
        }

        // stricter than the kernel, which leaves these operations out in a lifecycle hook: the module
        // is to send none of them. Deleting a frozen object is allowed
        for op in ops.as_array().unwrap() {
            if op["op"] == json!("delete") {
                continue;
            }
            let on = op.get("id").or(op.get("from")).and_then(Value::as_str);
            let into = op.get("room").and_then(Value::as_str);
            if on.or(into).is_some_and(|id| self.is_closed(id)) {
                return Err(error_status("room.protected", "closed", json!({}), 403));
            }
            if on.is_some_and(|id| self.objs.borrow().get(id).is_some_and(|o| o.frozen)) {
                return Err(error_status("object.frozen", "frozen", json!({}), 409));
            }
        }

        let mut local: BTreeMap<String, String> = BTreeMap::new();
        let resolve = |l: &BTreeMap<String, String>, s: &str| {
            l.get(s).cloned().unwrap_or_else(|| s.to_string())
        };
        for op in ops.as_array().unwrap() {
            match op["op"].as_str().unwrap() {
                "create" => {
                    let n = {
                        let mut n = self.next.borrow_mut();
                        *n += 1;
                        *n
                    };
                    let id = format!("o{n}");
                    let room = resolve(&local, op["room"].as_str().unwrap());
                    let mut o = Obj {
                        room,
                        ..Default::default()
                    };
                    for (t, a) in op["types"].as_object().unwrap() {
                        o.parts.insert(t.clone(), a.as_object().cloned().unwrap());
                    }
                    // @unique address
                    if let Some(addr) = o.parts.get(CONNECTION).and_then(|p| p.get("address"))
                        && self.objs.borrow().values().any(|x| {
                            x.parts.get(CONNECTION).and_then(|p| p.get("address")) == Some(addr)
                        })
                    {
                        return Err(error_status(
                            "integrity.not_unique",
                            "address",
                            json!({}),
                            409,
                        ));
                    }
                    // @unique ownerId of a space
                    if let Some(who) = o.parts.get(SPACE).and_then(|p| p.get("ownerId"))
                        && self
                            .objs
                            .borrow()
                            .values()
                            .any(|x| x.parts.get(SPACE).and_then(|p| p.get("ownerId")) == Some(who))
                    {
                        return Err(error_status(
                            "value.not_unique",
                            "ownerId",
                            json!({ "attribute": "ownerId" }),
                            409,
                        ));
                    }
                    self.objs.borrow_mut().insert(id.clone(), o);
                    local.insert(op["ref"].as_str().unwrap().into(), id);
                }
                "update" => {
                    let id = resolve(&local, op["id"].as_str().unwrap());
                    let mut objs = self.objs.borrow_mut();
                    let o = objs.get_mut(&id).ok_or("object.not_found")?;
                    o.version += 1;
                    for (t, a) in op["types"].as_object().unwrap() {
                        let p = o.parts.get_mut(t).ok_or("type.not_attached")?;
                        for (k, v) in a.as_object().unwrap() {
                            if v.is_null() {
                                p.remove(k);
                            } else {
                                p.insert(k.clone(), v.clone());
                            }
                        }
                    }
                }
                "attach" => {
                    let id = resolve(&local, op["id"].as_str().unwrap());
                    let mut objs = self.objs.borrow_mut();
                    let o = objs.get_mut(&id).ok_or("object.not_found")?;
                    o.version += 1;
                    let t = op["type"].as_str().unwrap().to_string();
                    let values = op["values"].as_object().cloned().unwrap();
                    let values = values.into_iter().filter(|(_, v)| !v.is_null()).collect();
                    assert!(o.parts.insert(t, values).is_none(), "attached twice");
                }
                "detach" => {
                    let id = resolve(&local, op["id"].as_str().unwrap());
                    let mut objs = self.objs.borrow_mut();
                    let o = objs.get_mut(&id).ok_or("object.not_found")?;
                    o.version += 1;
                    let t = op["type"].as_str().unwrap();
                    o.parts.remove(t).ok_or("type.not_attached")?;
                    // like the kernel (`reference.type_lost`)
                    assert!(
                        !o.refs
                            .iter()
                            .any(|(r, _, _)| r.starts_with(&format!("{t}."))),
                        "detached with links"
                    );
                }
                "link" => {
                    let from = resolve(&local, op["from"].as_str().unwrap());
                    let to = resolve(&local, op["to"].as_str().unwrap());
                    let r = op["reference"].as_str().unwrap().to_string();
                    self.objs
                        .borrow_mut()
                        .get_mut(&from)
                        .ok_or("object.not_found")?
                        .refs
                        .push((r, from.clone(), to));
                }
                "unlink" => {
                    let id = resolve(&local, op["id"].as_str().unwrap());
                    let end = op["end"].as_str().unwrap().to_string();
                    // like the kernel: `parent` and `subtasks` are the two ends of one reference
                    if let Some(r) = op.get("reference").and_then(Value::as_str) {
                        assert!(
                            r.ends_with(&format!(".{end}")) || reverse_end(r) == end,
                            "{r} {end}"
                        );
                    }
                    let mut objs = self.objs.borrow_mut();
                    if let Some(o) = objs.get_mut(&id) {
                        o.refs.retain(|(r, _, _)| !r.ends_with(&format!(".{end}")));
                    }
                    // the other end of the reference
                    for o in objs.values_mut() {
                        o.refs.retain(|(r, _, t)| t != &id || reverse_end(r) != end);
                    }
                }
                "delete" => {
                    let id = resolve(&local, op["id"].as_str().unwrap());
                    let mut objs = self.objs.borrow_mut();
                    objs.remove(&id);
                    // the links others hold stay (from kernel 0.13.0-beta.1 on)
                    for o in objs.values_mut() {
                        o.refs.retain(|(_, f, _)| f != &id);
                    }
                }
                other => panic!("op {other}"),
            }
        }
        Ok(serde_json::to_value(local).unwrap())
    }
    fn order_as_assigner(&self, order: &Value) -> Result<Value, String> {
        // the kernel takes an assignment only alone, with the link of its holder
        let ops = order.as_array().unwrap();
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0]["types"].as_object().unwrap().len(), 1);
        assert!(ops[0]["types"].get(ASSIGNMENT).is_some());
        assert_eq!(ops[1]["reference"], json!("base:Assignment.holder"));
        self.assigned.borrow_mut().push(order.clone());
        self.order_as_system(order)
    }
    /// Every type checked here has one attempt or reports `final`: the failure is there at once.
    fn fail_as_system(&self, id: &str, request: &Value) -> Result<Value, String> {
        let t = request["type"].as_str().unwrap();
        if self.is_closed(id) {
            return Err(error_status("rights.denied", "closed", json!({}), 403));
        }
        if self.held.borrow().iter().any(|h| h == id) {
            return Err(error_status("lock.held", "held", json!({}), 409));
        }
        let mut objs = self.objs.borrow_mut();
        let o = objs.get_mut(id).ok_or("object.not_found")?;
        assert!(o.parts.contains_key(t), "failure.not_attached");
        let failure = format!("{t}Failure");
        if o.parts.contains_key(&failure) {
            return Err(error_status("failure.open", "open", json!({}), 409));
        }
        o.parts.insert(failure, Default::default());
        self.failed
            .borrow_mut()
            .push((id.to_string(), request.clone()));
        Ok(json!({ "failed": true }))
    }
    fn blockers_as_system(&self, ids: &[String]) -> Result<Value, String> {
        // the kernel tries the delete, and that meets the lock of the drone
        if self.held.borrow().iter().any(|h| ids.contains(h)) {
            return Err(error_status("lock.held", "held", json!({}), 409));
        }
        let objs = self.objs.borrow();
        let found: Vec<Value> = objs
            .values()
            .filter(|o| !o.frozen)
            .flat_map(|o| &o.refs)
            // no ids: what the deletes so far leave in the way
            .filter(|(_, from, to)| {
                if ids.is_empty() {
                    !objs.contains_key(to)
                } else {
                    ids.contains(to) && !ids.contains(from)
                }
            })
            .map(|(r, from, to)| {
                let (type_, field) = r.rsplit_once('.').unwrap();
                json!({ "object": from, "type": type_, "field": field, "target": to })
            })
            .collect();
        Ok(json!({ "total": found.len(), "blockers": found, "more_hidden": false }))
    }
    fn now(&self) -> DateTime<Utc> {
        *self.now.borrow()
    }
}

fn eid(e: &str) -> String {
    serde_json::from_str::<Value>(e).unwrap()["error_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn cp(address: &str) -> Value {
    json!({ "room": "r1", "address": address, "importSince": "2026-11-01T00:00:00Z" })
}

/// anna may connect in r1 and starts a connection to anna@firma.de
fn started(m: &Mock) -> (String, String) {
    m.person("anna", "Anna@Firma.de");
    m.allow("anna", "r1");
    let r = connect(m.as_("anna"), &cp("anna@firma.de")).unwrap();
    (
        r["connection"].as_str().unwrap().to_string(),
        r["signIn"].as_str().unwrap().to_string(),
    )
}

fn connected(m: &Mock) -> (String, String) {
    m.person("anna", "Anna@Firma.de");
    m.allow("anna", "r1");
    let r = connect(m.as_("anna"), &cp("anna@firma.de")).unwrap();
    let c = r["connection"].as_str().unwrap().to_string();
    let si = r["signIn"].as_str().unwrap().to_string();
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    sign_in_code(m.as_("drone"), &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD-1234", "expiresAt": "2026-12-04T10:10:00Z" })).unwrap();
    sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "AAAAAAAA-1111-2222-3333-444444444444", "oid": "o-1", "account": "anna@firma.de" })).unwrap();
    (c, si)
}

#[test]
fn connect_puts_the_connection_in_the_room_and_the_signin_in_the_space() {
    let m = Mock::new();
    let (c, si) = started(&m);
    assert_eq!(m.a(&c, CONNECTION, "address"), json!("anna@firma.de"));
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("anmeldung"));
    assert_eq!(
        m.a(&c, CONNECTION, "importSince"),
        json!("2026-11-01T00:00:00Z")
    );
    assert_eq!(m.a(&c, CONNECTION, "importState"), json!("aus"));
    assert_eq!(m.view(&c).unwrap()["room"], json!("r1"));
    // the sign-in lies in anna's own room, not in r1
    let si_room = m.view(&si).unwrap()["room"].as_str().unwrap().to_string();
    assert_ne!(si_room, "r1");
    assert_eq!(m.count(SPACE), 1);
    // the address need not be the login's; any number of mailboxes
    let r = connect(m.as_("anna"), &cp("buchhaltung@kunde.de")).unwrap();
    assert_eq!(
        m.a(r["connection"].as_str().unwrap(), CONNECTION, "address"),
        json!("buchhaltung@kunde.de")
    );
    assert_eq!(m.count(SPACE), 1);
    // a sign-in while one runs is refused
    assert_eq!(
        eid(&sign_in(m.as_("anna"), &json!({ "id": c })).unwrap_err()),
        "pz.sign_in_running"
    );
}

#[test]
fn connect_needs_the_right_in_the_room_and_a_good_address() {
    let m = Mock::new();
    assert_eq!(
        eid(&connect(m.as_("drone"), &cp("x@firma.de")).unwrap_err()),
        "pz.person_required"
    );
    m.person("ben", "ben@firma.de");
    assert_eq!(
        eid(&connect(m.as_("ben"), &cp("ben@firma.de")).unwrap_err()),
        "pz.not_allowed"
    );
    m.allow("ben", "r2");
    assert_eq!(
        eid(&connect(m.as_("ben"), &cp("ben@firma.de")).unwrap_err()),
        "pz.not_allowed"
    );
    m.allow("ben", "r1");
    for bad in [
        "",
        "ben",
        "a@b",
        "a@b@c.de",
        "a b@c.de",
        "<x>@c.de",
        "a@.de",
        "a@c.de\u{202e}x",
        "a\r\nb@c.de",
    ] {
        assert_eq!(
            eid(&connect(m.as_("ben"), &cp(bad)).unwrap_err()),
            "pz.bad_address",
            "{bad:?}"
        );
    }
    assert_eq!(
        eid(&connect(
            m.as_("ben"),
            &json!({ "room": "r1", "address": "ben@firma.de" })
        )
        .unwrap_err()),
        "pz.bad_params"
    );
    assert_eq!(eid(&connect(m.as_("ben"), &json!({ "room": "r1", "address": "ben@firma.de", "importSince": "2027-01-01T00:00:00Z" })).unwrap_err()), "pz.bad_params");
    // upper case is folded
    let r = connect(m.as_("ben"), &cp("Ben@Firma.DE")).unwrap();
    assert_eq!(
        m.a(r["connection"].as_str().unwrap(), CONNECTION, "address"),
        json!("ben@firma.de")
    );
}

#[test]
fn a_mailbox_is_connected_once_in_the_tenant() {
    let m = Mock::new();
    started(&m);
    m.person("ben", "ben@firma.de");
    m.allow("ben", "r2");
    assert_eq!(eid(&connect(m.as_("ben"), &json!({ "room": "r2", "address": "ANNA@firma.de", "importSince": "2026-11-01T00:00:00Z" })).unwrap_err()), "pz.mailbox_connected");
    // a never connected address whose sign-in ended is free again
    let m = Mock::new();
    let (c, si) = started(&m);
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    m.person("ben", "ben@firma.de");
    m.allow("ben", "r2");
    let r = connect(
        m.as_("ben"),
        &json!({ "room": "r2", "address": "anna@firma.de", "importSince": "2026-11-01T00:00:00Z" }),
    )
    .unwrap();
    assert!(m.view(&c).is_none());
    assert_eq!(
        m.view(r["connection"].as_str().unwrap()).unwrap()["room"],
        json!("r2")
    );
    // once connected it stays reserved, also when disconnected
    let m = Mock::new();
    let (c, _) = connected(&m);
    disconnect(m.as_("anna"), &json!({ "id": c })).unwrap();
    forgotten(m.as_("drone"), &json!({ "id": c })).unwrap();
    m.person("ben", "ben@firma.de");
    m.allow("ben", "r2");
    assert_eq!(eid(&connect(m.as_("ben"), &json!({ "room": "r2", "address": "anna@firma.de", "importSince": "2026-11-01T00:00:00Z" })).unwrap_err()), "pz.mailbox_connected");
}

#[test]
fn a_connection_stays_with_its_first_account() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    let si = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap()["signIn"]
        .as_str()
        .unwrap()
        .to_string();
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    sign_in_code(
        m.as_("drone"),
        &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD" }),
    )
    .unwrap();
    assert_eq!(eid(&sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "aaaaaaaa-1111-2222-3333-444444444444", "oid": "o-2", "account": "anna@firma.de" })).unwrap_err()), "pz.other_account");
    sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "aaaaaaaa-1111-2222-3333-444444444444", "oid": "o-1", "account": "anna@firma.de" })).unwrap();
}

#[test]
fn full_sign_in_and_generation() {
    let m = Mock::new();
    let (c, si) = connected(&m);
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("verbunden"));
    assert_eq!(m.a(&c, CONNECTION, "generation"), json!(1));
    assert_eq!(
        m.a(&c, CONNECTION, "msTenant"),
        json!("aaaaaaaa-1111-2222-3333-444444444444")
    );
    assert_eq!(m.a(&si, SIGNIN, "status"), json!("fertig"));
    assert_eq!(m.a(&si, SIGNIN, "userCode"), Value::Null);
    // the settings no longer fix a directory
    assert_eq!(m.a("cfg", CONFIG, "msTenant"), Value::Null);
    // sign in again: before = verbunden
    sign_in(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "statusBefore"), json!("verbunden"));
}

#[test]
fn only_the_named_drone_reports_and_in_order() {
    let m = Mock::new();
    let (_, si) = started(&m);
    m.put("rogue", "root", DRONE_ACCOUNT, json!({}));
    assert_eq!(
        eid(&sign_in_start(m.as_("rogue"), &json!({ "id": si })).unwrap_err()),
        "pz.not_the_drone"
    );
    assert_eq!(
        eid(&sign_in_code(
            m.as_("drone"),
            &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD" })
        )
        .unwrap_err()),
        "pz.wrong_state"
    );
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    assert_eq!(
        eid(&sign_in_code(
            m.as_("drone"),
            &json!({ "id": si, "codeKind": "evil", "userCode": "ABCD" })
        )
        .unwrap_err()),
        "pz.bad_code_kind"
    );
    assert_eq!(
        eid(&sign_in_code(
            m.as_("drone"),
            &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "<a href>" })
        )
        .unwrap_err()),
        "pz.bad_user_code"
    );
    let r = sign_in_code(m.as_("drone"), &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD", "expiresAt": "2027-01-01T00:00:00Z" })).unwrap();
    assert_eq!(r["expiresAt"], json!("2026-12-04T10:15:00Z"));
    assert_eq!(
        eid(&sign_in_code(
            m.as_("drone"),
            &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "EFGH" })
        )
        .unwrap_err()),
        "pz.wrong_state"
    );
    assert_eq!(eid(&sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "cccccccc-1111-2222-3333-444444444444", "oid": "o", "account": "boss@firma.de" })).unwrap_err()), "pz.account_mismatch");
    m.later(16);
    assert_eq!(eid(&sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "cccccccc-1111-2222-3333-444444444444", "oid": "o", "account": "anna@firma.de" })).unwrap_err()), "pz.wrong_state");
}

#[test]
fn other_directories_are_fine() {
    let m = Mock::new();
    connected(&m);
    let r = connect(m.as_("anna"), &cp("carl@other.de")).unwrap();
    let si = r["signIn"].as_str().unwrap().to_string();
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    sign_in_code(
        m.as_("drone"),
        &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD" }),
    )
    .unwrap();
    sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "bbbbbbbb-1111-2222-3333-444444444444", "oid": "o", "account": "carl@other.de" })).unwrap();
    assert_eq!(
        m.a(r["connection"].as_str().unwrap(), CONNECTION, "status"),
        json!("verbunden")
    );
}

#[test]
fn failed_and_cancelled_sign_ins_go_back() {
    let m = Mock::new();
    let (c, si) = started(&m);
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    sign_in_failed(m.as_("drone"), &json!({ "id": si, "status": "abgelehnt", "error": { "class": "target", "code": "pz.account_mismatch<script>" } })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
    assert_eq!(
        m.a(&si, SIGNIN, "result"),
        json!("{\"class\":\"target\",\"code\":\"pz.account_mismatchscript\"}")
    );
    let si2 = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap()["signIn"]
        .as_str()
        .unwrap()
        .to_string();
    // someone else, even with rights in the room, cannot cancel anna's sign-in
    m.person("ben", "ben@firma.de");
    m.allow("ben", "r1");
    assert_eq!(
        eid(&cancel_sign_in(m.as_("ben"), &json!({ "id": si2 })).unwrap_err()),
        "pz.not_found"
    );
    cancel_sign_in(m.as_("anna"), &json!({ "id": si2 })).unwrap();
    assert_eq!(m.a(&si2, SIGNIN, "status"), json!("abgebrochen"));
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
    // ben may sign in on the connection of his room; the code lies in his own room
    let si3 = sign_in(m.as_("ben"), &json!({ "id": c })).unwrap()["signIn"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(m.view(&si3).unwrap()["room"], m.view(&si2).unwrap()["room"]);
}

#[test]
fn disconnect_and_remove_wait_for_the_drone() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    m.person("ben", "ben@firma.de");
    m.allow("ben", "r2");
    assert_eq!(
        eid(&disconnect(m.as_("ben"), &json!({ "id": c })).unwrap_err()),
        "pz.not_found"
    );
    assert_eq!(
        eid(&sign_in(m.as_("ben"), &json!({ "id": c })).unwrap_err()),
        "pz.not_found"
    );
    disconnect(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
    assert_eq!(m.a(&c, FORGET, "then"), json!("keep"));
    assert_eq!(
        eid(&sign_in(m.as_("anna"), &json!({ "id": c })).unwrap_err()),
        "pz.busy"
    );
    forgotten(m.as_("drone"), &json!({ "id": c })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
    assert_eq!(m.count(FORGET), 0);
    assert_eq!(m.a(&c, CONNECTION, "revokeHint"), json!(true));
    assert_eq!(
        eid(&forgotten(m.as_("drone"), &json!({ "id": c })).unwrap_err()),
        "pz.wrong_state"
    );
    remove(m.as_("admin"), &json!({ "id": c })).unwrap();
    assert_eq!(m.a(&c, FORGET, "then"), json!("delete"));
    forgotten(m.as_("drone"), &json!({ "id": c })).unwrap();
    assert_eq!(m.count(CONNECTION), 0);
    assert_eq!(m.count(SIGNIN), 0);
    // the same mailbox can be connected again
    let again = connect(m.as_("anna"), &cp("anna@firma.de")).unwrap();
    assert_eq!(
        m.a(again["connection"].as_str().unwrap(), CONNECTION, "address"),
        json!("anna@firma.de")
    );
}

#[test]
fn force_remove_only_after_seven_days_by_admin() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    remove(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert_eq!(
        eid(&force_remove(m.as_("anna"), &json!({ "id": c })).unwrap_err()),
        "pz.not_found"
    );
    assert_eq!(
        eid(&force_remove(m.as_("admin"), &json!({ "id": c })).unwrap_err()),
        "pz.not_stuck"
    );
    m.later(7 * 24 * 60);
    force_remove(m.as_("admin"), &json!({ "id": c })).unwrap();
    assert_eq!(m.count(CONNECTION), 0);
}

#[test]
fn connection_state_only_from_connected() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    connection_state(m.as_("drone"), &json!({ "id": c })).unwrap();
    connection_state(m.as_("drone"), &json!({ "id": c, "status": "abgelaufen", "error": { "class": "auth", "code": "invalid_grant" } })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("abgelaufen"));
    connection_state(m.as_("drone"), &json!({ "id": c, "status": "fehler" })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("abgelaufen"));
    assert_eq!(
        eid(
            &connection_state(m.as_("drone"), &json!({ "id": c, "status": "verbunden" }))
                .unwrap_err()
        ),
        "pz.bad_params"
    );
}

/// The task part of an object with its assignees.
fn task(m: &Mock, id: &str) -> Option<(Value, Vec<String>)> {
    let v = m.view(id)?;
    let t = part(&v, TASK)?.clone();
    Some((Value::Object(t), m.ends_as_system(id, "assignees").unwrap()))
}

fn expired(m: &Mock, c: &str) {
    connection_state(m.as_("drone"), &json!({ "id": c, "status": "abgelaufen", "error": { "class": "auth", "code": "invalid_grant" } })).unwrap();
}

#[test]
fn an_expired_sign_in_is_a_task_for_the_person_until_the_next_one() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    assert!(task(&m, &c).is_none());
    expired(&m, &c);
    let (t, who) = task(&m, &c).unwrap();
    assert_eq!(t["subject"], json!("Postfach anna@firma.de: neu anmelden"));
    assert_eq!((&t["status"], t.get("role")), (&json!("open"), None));
    assert_eq!(who, ["anna"]);
    // reported again: still one task (the mock refuses a second one)
    expired(&m, &c);
    // a sign-in that was cancelled leaves it
    m.later(60);
    let si = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap()["signIn"].clone();
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    assert!(task(&m, &c).is_some());
    // one that worked takes it off
    let si = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap()["signIn"].clone();
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    sign_in_code(m.as_("drone"), &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD-1234", "expiresAt": "2026-12-04T11:10:00Z" })).unwrap();
    assert!(task(&m, &c).is_some());
    sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "AAAAAAAA-1111-2222-3333-444444444444", "oid": "o-1", "account": "anna@firma.de" })).unwrap();
    assert!(task(&m, &c).is_none());
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("verbunden"));
}

#[test]
fn the_task_goes_when_nobody_wants_the_connection() {
    for end in [disconnect, remove] {
        let m = Mock::new();
        let (c, _) = connected(&m);
        connection_state(m.as_("drone"), &json!({ "id": c, "status": "fehler" })).unwrap();
        assert!(task(&m, &c).is_some());
        end(m.as_("anna"), &json!({ "id": c })).unwrap();
        assert!(task(&m, &c).is_none());
    }
    // the drone ends the connection: there is nothing to sign in to
    let m = Mock::new();
    let (c, _) = connected(&m);
    connection_state(m.as_("drone"), &json!({ "id": c, "status": "trennen" })).unwrap();
    assert!(task(&m, &c).is_none());
}

#[test]
fn a_token_not_dropped_for_a_day_is_a_task_until_the_drone_reports() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    disconnect(m.as_("anna"), &json!({ "id": c })).unwrap();
    // the page shows by this that the token is still there
    assert_eq!(m.a(&c, CONNECTION, "revokeHint"), json!(false));
    m.later(23 * 60);
    check_tasks(m.as_("system"), &json!({})).unwrap();
    assert!(task(&m, &c).is_none());
    m.later(60);
    check_tasks(m.as_("system"), &json!({})).unwrap();
    let (t, who) = task(&m, &c).unwrap();
    assert_eq!(
        t["subject"],
        json!("Postfach anna@firma.de: Zugriff bei Microsoft entziehen")
    );
    assert_eq!(who, ["anna"]);
    // the person revoked it: the task stays closed
    m.objs
        .borrow_mut()
        .get_mut(&c)
        .unwrap()
        .parts
        .get_mut(TASK)
        .unwrap()
        .insert("status".into(), json!("done"));
    let r = check_tasks(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r["changed"], json!([]));
    // to be removed as well: the task stays until the token is gone
    remove(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert!(task(&m, &c).is_some());
    let r = forgotten(m.as_("drone"), &json!({ "id": c })).unwrap();
    assert_eq!(r["deleted"], json!(true));
    assert_eq!(m.count(CONNECTION), 0);
}

#[test]
fn the_token_is_dropped_before_the_address_is_free() {
    let m = Mock::new();
    m.person("anna", "anna@firma.de");
    m.allow("anna", "r1");
    let r = connect(m.as_("anna"), &cp("anna@firma.de")).unwrap();
    let c = r["connection"].as_str().unwrap().to_string();
    disconnect(m.as_("anna"), &json!({ "id": c })).unwrap();
    // never signed in, but the drone may hold a token of a sign-in it could not report
    assert_eq!(
        eid(&connect(m.as_("anna"), &cp("anna@firma.de")).unwrap_err()),
        "pz.mailbox_connected"
    );
    forgotten(m.as_("drone"), &json!({ "id": c })).unwrap();
    connect(m.as_("anna"), &cp("anna@firma.de")).unwrap();
}

#[test]
fn setup_turns_the_old_states_into_work() {
    for (old, then) in [("trennen", "keep"), ("entfernen", "delete")] {
        let m = Mock::new();
        let (c, _) = connected(&m);
        m.objs
            .borrow_mut()
            .get_mut(&c)
            .unwrap()
            .parts
            .get_mut(CONNECTION)
            .unwrap()
            .insert("status".into(), json!(old));
        let since = m.a(&c, CONNECTION, "statusAt");
        m.later(60);
        run_setup(&m);
        run_setup(&m);
        assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
        assert_eq!(m.a(&c, FORGET, "then"), json!(then));
        assert_eq!(m.a(&c, FORGET, "requestedAt"), since);
    }
}

#[test]
fn nobody_discards_the_work_of_dropping_a_token() {
    let m = Mock::new();
    let p = json!({ "type": CONNECTION, "on": "detach", "typeName": FORGET });
    assert_eq!(
        eid(&check_write(m.as_("admin"), &p).unwrap_err()),
        "pz.token_not_dropped"
    );
    check_write(m.as_("system"), &p).unwrap();
}

fn still(m: &Mock) -> Value {
    check_fetching(m.as_("system"), &json!({})).unwrap()["failed"].clone()
}

fn beat(m: &Mock, connections: Value) -> Value {
    alive(m.as_("drone"), &json!({ "connections": connections })).unwrap()["connections"].clone()
}

#[test]
fn nobody_misses_a_drone_without_connections() {
    let m = Mock::new();
    run_setup(&m);
    m.later(7 * 60);
    assert_eq!(still(&m), json!([]));
}

#[test]
fn a_silent_drone_is_one_failure_for_all_connections() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    assert_eq!(beat(&m, json!([c])), json!([c]));
    m.later(5 * 60);
    assert_eq!(still(&m), json!([]));
    m.later(60);
    assert_eq!(still(&m), json!(["cfg"]));
    // it stands in the list once
    assert_eq!(still(&m), json!([]));
    assert_eq!(m.failed.borrow().len(), 1);
    // back again: the connections get their time before they count
    beat(&m, json!([]));
    assert_eq!(still(&m), json!([]));
    for _ in 0..5 {
        m.later(60);
        beat(&m, json!([]));
        assert_eq!(still(&m), json!([]));
    }
    m.later(60);
    beat(&m, json!([]));
    assert_eq!(still(&m), json!([c]));
}

#[test]
fn a_drone_that_dies_after_its_last_word_leaves_no_failures_of_connections() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    m.later(7 * 60);
    beat(&m, json!([c]));
    for _ in 0..7 {
        m.later(60);
        beat(&m, json!([c]));
    }
    assert_eq!(still(&m), json!([]));
    // its last word names no connection, then it is gone
    m.later(50);
    beat(&m, json!([]));
    for _ in 0..11 {
        m.later(30);
        assert_eq!(still(&m), json!([]));
    }
    m.later(30);
    assert_eq!(still(&m), json!(["cfg"]));
    m.later(30);
    assert_eq!(still(&m), json!([]));
    assert_eq!(m.failed.borrow().len(), 1);
}

#[test]
fn a_kernel_that_was_away_does_not_blame_the_drone() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    beat(&m, json!([c]));
    assert_eq!(still(&m), json!([]));
    m.later(8 * 60);
    assert_eq!(still(&m), json!([]));
    beat(&m, json!([]));
    m.later(30);
    assert_eq!(still(&m), json!([]));
    // away again, and this time the drone stays away
    m.later(8 * 60);
    assert_eq!(still(&m), json!([]));
    m.later(30);
    assert_eq!(still(&m), json!(["cfg"]));
}

#[test]
fn a_failure_that_is_open_already_is_no_error() {
    let m = Mock::new();
    run_setup(&m);
    let one = || report(m.as_("system"), "cfg", DRONE_CHECK, "x", None);
    assert_eq!(one(), Ok(true));
    assert_eq!(one(), Ok(false));
}

#[test]
fn a_connection_that_is_not_fetched_is_a_failure_of_its_own() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    beat(&m, json!([c]));
    let error = json!({ "class": "import", "code": "mail.refused" });
    import_state(
        m.as_("drone"),
        &json!({ "id": c, "state": "fehler", "error": error }),
    )
    .unwrap();
    for _ in 0..6 {
        assert_eq!(still(&m), json!([]));
        m.later(60);
        beat(&m, json!([]));
    }
    assert_eq!(still(&m), json!([c]));
    let failed = m.failed.borrow()[0].1.clone();
    assert_eq!(failed["type"], json!(FETCH_CHECK));
    assert_eq!(failed["final"], json!(true));
    assert!(failed["log"].as_str().unwrap().contains("mail.refused"));
}

#[test]
fn a_connection_waiting_for_a_person_is_no_standstill() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    m.person("ben", "ben@firma.de");
    beat(&m, json!([c]));
    expired(&m, &c);
    // an expired connection is not noted either
    assert_eq!(beat(&m, json!([c, "gone"])), json!([]));
    for _ in 0..8 {
        m.later(60);
        beat(&m, json!([]));
    }
    assert_eq!(still(&m), json!([]));
}

#[test]
fn a_pause_keeps_the_sign_in_and_is_no_standstill() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    beat(&m, json!([c]));
    let p = json!({ "id": c });
    let done = pause_fetching(m.as_("anna"), &p).unwrap();
    assert_eq!(done, json!({ "connection": c, "fetching": false }));
    let since = m.a(&c, CONNECTION, "fetchPausedAt");
    assert!(since.is_string());
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("verbunden"));
    assert_eq!(m.a(&c, CONNECTION, "importState"), json!("aus"));
    // a second call changes nothing
    m.later(60);
    pause_fetching(m.as_("anna"), &p).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "fetchPausedAt"), since);
    // the slice that was under way does not hide the pause, and the drone's word notes nothing
    let late = json!({ "id": c, "state": "fertig" });
    assert_eq!(
        import_state(m.as_("drone"), &late).unwrap()["importState"],
        json!("aus")
    );
    assert_eq!(m.a(&c, CONNECTION, "importState"), json!("aus"));
    assert_eq!(beat(&m, json!([c])), json!([]));
    for _ in 0..8 {
        m.later(60);
        beat(&m, json!([]));
        assert_eq!(still(&m), json!([]));
    }
    // resumed: six hours from now on
    let done = resume_fetching(m.as_("anna"), &p).unwrap();
    assert_eq!(done, json!({ "connection": c, "fetching": true }));
    assert!(m.a(&c, CONNECTION, "fetchPausedAt").is_null());
    assert_eq!(still(&m), json!([]));
    import_state(m.as_("drone"), &late).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "importState"), json!("fertig"));
    for _ in 0..5 {
        m.later(60);
        beat(&m, json!([]));
        assert_eq!(still(&m), json!([]));
    }
    m.later(60);
    beat(&m, json!([]));
    assert_eq!(still(&m), json!([c]));
}

#[test]
fn who_may_pause_and_who_may_resume() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    let p = json!({ "id": c });
    m.person("ben", "ben@firma.de");
    assert_eq!(
        eid(&pause_fetching(m.as_("ben"), &p).unwrap_err()),
        "pz.not_found"
    );
    assert_eq!(
        eid(&pause_fetching(m.as_("drone"), &p).unwrap_err()),
        eid(&disconnect(m.as_("drone"), &p).unwrap_err())
    );
    // the administrator who wants to close the room, and the person who connected it without the
    // right at the room; to let mails in again takes that right
    pause_fetching(m.as_("admin"), &p).unwrap();
    assert!(resume_fetching(m.as_("admin"), &p).is_err());
    resume_fetching(m.as_("anna"), &p).unwrap();
    m.connectors.borrow_mut().clear();
    pause_fetching(m.as_("anna"), &p).unwrap();
    assert!(resume_fetching(m.as_("anna"), &p).is_err());
    assert!(m.a(&c, CONNECTION, "fetchPausedAt").is_string());
}

#[test]
fn a_pause_outlasts_a_new_sign_in() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    let p = json!({ "id": c });
    pause_fetching(m.as_("anna"), &p).unwrap();
    expired(&m, &c);
    resume_fetching(m.as_("anna"), &p).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("abgelaufen"));
    pause_fetching(m.as_("anna"), &p).unwrap();
    sign_in(m.as_("anna"), &p).unwrap();
    assert!(m.a(&c, CONNECTION, "fetchPausedAt").is_string());
}

#[test]
fn resumed_during_a_sign_in_that_is_cancelled_is_no_standstill() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    let p = json!({ "id": c });
    pause_fetching(m.as_("anna"), &p).unwrap();
    for _ in 0..8 {
        m.later(60);
        beat(&m, json!([]));
        assert_eq!(still(&m), json!([]));
    }
    let si = sign_in(m.as_("anna"), &p).unwrap()["signIn"].clone();
    resume_fetching(m.as_("anna"), &p).unwrap();
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("verbunden"));
    assert_eq!(still(&m), json!([]));
}

#[test]
fn a_report_of_the_drone_just_before_the_pause_is_told_as_busy() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    let id = c.clone();
    *m.before_order.borrow_mut() = Some(Box::new(move |m: &Mock| {
        m.objs.borrow_mut().get_mut(&id).unwrap().version += 1;
    }));
    let e = pause_fetching(m.as_("anna"), &json!({ "id": c })).unwrap_err();
    assert_eq!(eid(&e), "pz.busy");
}

#[test]
fn old_entries_hide_nobody_and_a_lock_is_waited_for() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    beat(&m, json!([c]));
    // more disconnected mailboxes than one run looks at, all before `c`
    let old = json!({ "okAt": "2026-01-01T00:00:00Z" });
    for i in 0..520 {
        let id = format!("a{i:03}");
        assert!(id < c);
        m.put(&id, "r1", CONNECTION, json!({ "status": "getrennt" }));
        let mut objs = m.objs.borrow_mut();
        let parts = &mut objs.get_mut(&id).unwrap().parts;
        parts.insert(FETCH_CHECK.into(), old.as_object().unwrap().clone());
    }
    for _ in 0..6 {
        m.later(60);
        beat(&m, json!([]));
    }
    assert_eq!(still(&m), json!([]));
    assert_ne!(m.a("cfg", DRONE_CHECK, "checkedAfter"), Value::Null);
    // the second run gets to `c`, which somebody holds just now
    m.held.borrow_mut().push(c.clone());
    assert_eq!(still(&m), json!([]));
    assert_eq!(m.a("cfg", DRONE_CHECK, "checkedAfter"), Value::Null);
    m.held.borrow_mut().clear();
    assert_eq!(still(&m), json!([]));
    assert_eq!(still(&m), json!([c]));
}

#[test]
fn on_a_slow_host_the_watch_goes_on_where_the_last_run_ended() {
    // one second per read, then so slow that the time is up before the first connection
    for ms in [1000, 4000] {
        let m = Mock::new();
        run_setup(&m);
        let (c, _) = connected(&m);
        beat(&m, json!([c]));
        for i in 0..5 {
            let id = format!("a{i}");
            m.put(&id, "r1", CONNECTION, json!({ "status": "getrennt" }));
            m.attach(&id, FETCH_CHECK, json!({ "okAt": "2026-01-01T00:00:00Z" }));
        }
        for _ in 0..6 {
            m.later(60);
            beat(&m, json!([]));
        }
        *m.slow_read.borrow_mut() = ms;
        let mut runs = 0;
        loop {
            let began = *m.now.borrow();
            let failed = still(&m);
            runs += 1;
            // the settings, and at least one connection
            let most = Duration::milliseconds((3 * ms).max(WORK_SECONDS * 1000 + ms));
            assert!(*m.now.borrow() - began <= most);
            if failed == json!([c]) {
                break;
            }
            assert_eq!(failed, json!([]));
            assert!(runs < 7, "{ms}");
        }
        assert!(runs > 1, "{ms}");
    }
}

#[test]
fn an_update_during_a_sign_in_starts_the_watch() {
    let m = Mock::new();
    run_setup(&m);
    let (c, _) = connected(&m);
    sign_in(m.as_("anna"), &json!({ "id": c })).unwrap();
    m.objs
        .borrow_mut()
        .get_mut(&c)
        .unwrap()
        .parts
        .remove(FETCH_CHECK);
    run_setup(&m);
    assert_ne!(m.a(&c, FETCH_CHECK, "okAt"), Value::Null);
}

#[test]
fn nobody_ends_the_watch_by_discarding() {
    let m = Mock::new();
    for (type_, t) in [(CONNECTION, FETCH_CHECK), (CONFIG, DRONE_CHECK)] {
        let p = json!({ "type": type_, "on": "detach", "typeName": t });
        assert_eq!(
            eid(&check_write(m.as_("kernel"), &p).unwrap_err()),
            "pz.still_watched"
        );
        let p = json!({ "type": type_, "on": "attach", "typeName": format!("{t}Failure") });
        check_write(m.as_("kernel"), &p).unwrap();
    }
}

/// The hooks also run when the kernel writes a failure, and the kernel is not the carrier.
#[test]
fn the_kernel_writes_failures_and_retries_them() {
    let m = Mock::new();
    let kernel = m.as_("kernel");
    for on in ["attach", "detach"] {
        let p = json!({ "type": CONNECTION, "on": on, "typeName": FORGET_FAILURE });
        check_write(kernel, &p).unwrap();
    }
    let update =
        |types: Value| json!({ "type": CONNECTION, "on": "update", "op": { "types": types } });
    let noted = json!({ "resolution": "retried" });
    check_write(kernel, &update(json!({ FORGET_FAILURE: noted }))).unwrap();
    let both = update(json!({ FORGET_FAILURE: noted, CONNECTION: { "status": "verbunden" } }));
    assert_eq!(
        eid(&check_write(kernel, &both).unwrap_err()),
        "pz.write_via_operations"
    );
}

#[test]
fn without_an_active_account_the_role_gets_the_task() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    m.attach(
        "anna",
        ACCOUNT,
        json!({ "login": "anna", "deactivated": true }),
    );
    expired(&m, &c);
    let (t, who) = task(&m, &c).unwrap();
    assert_eq!(t["role"], json!(PROCESS_OWNER));
    assert!(who.is_empty());
}

#[test]
fn links_others_made_at_the_task_do_not_keep_it() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    m.person("ben", "ben@firma.de");
    expired(&m, &c);
    m.order_as_system(&json!([
        { "op": "link", "reference": "tasks:Task.assignees", "from": c, "to": "ben" },
        { "op": "link", "reference": "tasks:Task.escalateTo", "from": c, "to": "ben" },
        { "op": "link", "reference": "tasks:Task.concerns", "from": c, "to": "r1" },
    ]))
    .unwrap();
    disconnect(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert!(task(&m, &c).is_none());
    assert!(m.ends_as_system(&c, "escalateTo").unwrap().is_empty());
}

#[test]
fn the_schedule_keeps_the_task_open_and_in_active_hands() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    m.person("ben", "ben@firma.de");
    expired(&m, &c);
    let run = |m: &Mock| check_tasks(m.as_("system"), &json!({})).unwrap()["changed"].clone();
    assert_eq!(run(&m), json!([]));
    // closed by hand: the sign-in is still missing
    m.order_as_system(
        &json!([{ "op": "update", "id": c, "types": { TASK: { "status": "done" } } }]),
    )
    .unwrap();
    assert_eq!(run(&m), json!([c]));
    assert_eq!(task(&m, &c).unwrap().0["status"], json!("open"));
    // handed on to somebody active: stays
    m.order_as_system(&json!([
        { "op": "unlink", "id": c, "end": "assignees" },
        { "op": "link", "reference": "tasks:Task.assignees", "from": c, "to": "ben" },
    ]))
    .unwrap();
    assert_eq!(run(&m), json!([]));
    // that one leaves: back to the person who connected
    let leave = |who: &str| m.attach(who, ACCOUNT, json!({ "login": who, "deactivated": true }));
    leave("ben");
    assert_eq!(run(&m), json!([c]));
    assert_eq!(task(&m, &c).unwrap().1, ["anna"]);
    // and when that person has left as well: the role
    leave("anna");
    assert_eq!(run(&m), json!([c]));
    let (t, who) = task(&m, &c).unwrap();
    assert_eq!(t["role"], json!(PROCESS_OWNER));
    assert!(who.is_empty());
    assert_eq!(run(&m), json!([]));
    assert_eq!(
        eid(&check_tasks(m.as_("anna"), &json!({})).unwrap_err()),
        "pz.system_only"
    );
}

#[test]
fn a_task_with_subtasks_gets_no_role_and_holds_up_nobody() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    expired(&m, &c);
    m.put(
        "sub",
        "r1",
        TASK,
        json!({ "subject": "x", "status": "open" }),
    );
    m.order_as_system(
        &json!([{ "op": "link", "reference": "tasks:Task.parent", "from": "sub", "to": c }]),
    )
    .unwrap();
    m.attach("anna", ACCOUNT, json!({ "deactivated": true }));
    assert_eq!(
        check_tasks(m.as_("system"), &json!({})).unwrap()["changed"],
        json!([])
    );
    assert_eq!(task(&m, &c).unwrap().0.get("role"), None);
}

#[test]
fn others_work_on_the_task_but_do_not_attach_it_or_take_it_off() {
    let m = Mock::new();
    let ok = |p: Value| check_write(m.as_("anna"), &p).is_ok();
    let update = |types: Value| json!({ "type": CONNECTION, "on": "update", "op": { "op": "update", "types": types } });
    assert!(ok(update(json!({ TASK: { "status": "in_progress" } }))));
    assert!(!ok(update(json!({ TASK: {}, CONNECTION: {} }))));
    assert!(ok(update(json!({ "tasks:Escalation": {} }))));
    assert!(!ok(update(json!({ "tasks:Deadline": {} }))));
    assert!(!ok(update(
        json!({ CONNECTION: { "status": "verbunden" } })
    )));
    assert!(!ok(update(json!({}))));
    // what would make a series of it, or change what the module says
    for name in ["recurrence", "subject", "origin", "role"] {
        assert!(
            !ok(update(json!({ TASK: { "status": "open", name: "x" } }))),
            "{name}"
        );
    }
    for on in ["attach", "detach"] {
        let p = |t: &str| json!({ "type": CONNECTION, "on": on, "typeName": t });
        assert!(!ok(p(TASK)));
        assert!(!ok(p("tasks:Deadline")));
        // the records `tasks` keeps on every open or escalated task, from 0.8 on
        assert!(ok(p("tasks:Open")));
        assert!(ok(p("tasks:Escalation")));
        // nothing that belongs to a task
        assert!(!ok(p("tasks:Tray")));
        assert!(!ok(p("tasks:Absence")));
        assert!(!ok(p(SIGNIN)));
        assert!(ok(p("other:Mark")));
        assert!(check_write(m.as_("system"), &p(TASK)).is_ok());
    }
}

#[test]
fn setup_makes_the_task_for_connections_that_expired_before() {
    let m = Mock::new();
    m.person("anna", "anna@firma.de");
    for (id, st, before) in [
        ("gone", "abgelaufen", "verbunden"),
        ("again", "anmeldung", "abgelaufen"),
        ("first", "anmeldung", "getrennt"),
        ("fine", "verbunden", "getrennt"),
        ("off", "getrennt", "verbunden"),
    ] {
        m.put(id, "r1", CONNECTION, json!({ "address": format!("{id}@firma.de"), "ownerId": "anna", "status": st, "statusBefore": before, "importSince": "2026-12-01T00:00:00Z" }));
    }
    run_setup(&m);
    run_setup(&m);
    for (id, has) in [
        ("gone", true),
        ("again", true),
        ("first", false),
        ("fine", false),
        ("off", false),
    ] {
        assert_eq!(task(&m, id).is_some(), has, "{id}");
    }
    assert_eq!(task(&m, "gone").unwrap().1, ["anna"]);
}

#[test]
fn expire_ends_old_sign_ins() {
    let m = Mock::new();
    let (c, si) = started(&m);
    m.later(10);
    assert_eq!(
        expire_sign_ins(m.as_("system"), &json!({})).unwrap()["expired"],
        json!([])
    );
    m.later(25);
    assert_eq!(
        expire_sign_ins(m.as_("system"), &json!({})).unwrap()["expired"],
        json!([si])
    );
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
}

#[test]
fn ended_sign_ins_are_deleted_after_30_days() {
    let m = Mock::new();
    let (c, old) = started(&m);
    cancel_sign_in(m.as_("anna"), &json!({ "id": old })).unwrap();
    let run =
        |m: &Mock| delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap()["deleted"].clone();
    // to the minute: at 30 days it stays, after them it goes
    m.later(KEEP_ENDED_DAYS * 24 * 60);
    assert_eq!(run(&m), json!([]));
    let open = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap()["signIn"].clone();
    m.later(1);
    assert_eq!(run(&m), json!([old]));
    // an open sign-in stays, however old; the connection is untouched
    m.later(KEEP_ENDED_DAYS * 24 * 60 + 1);
    assert_eq!(run(&m), json!([]));
    assert_eq!(
        m.a(open.as_str().unwrap(), SIGNIN, "status"),
        json!("wartet")
    );
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("anmeldung"));
    assert_eq!(
        eid(&delete_ended_sign_ins(m.as_("anna"), &json!({})).unwrap_err()),
        "pz.system_only"
    );
}

/// `n` ended sign-ins in the closed room r2, before all others in the order of the kernel, and one
/// in the open room r1 behind them.
fn ended_behind_closed(m: &Mock, n: usize) {
    let ended = json!({ "status": "fertig", "requestedAt": ts(*m.now.borrow()) });
    for i in 0..n {
        m.put(&format!("a{i:03}"), "r2", SIGNIN, ended.clone());
    }
    m.put("b", "r1", SIGNIN, ended);
    m.closed.borrow_mut().push("r2".into());
    m.later(KEEP_ENDED_DAYS * 24 * 60 + 1);
}

#[test]
fn sign_ins_that_stay_do_not_hide_one_on_a_later_page() {
    let m = Mock::new();
    ended_behind_closed(&m, 250);
    let r = delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r["deleted"], json!(["b"]));
}

#[test]
fn a_slow_host_still_deletes_one_but_the_run_ends() {
    let run = |before: usize, ms: i64| {
        let m = Mock::new();
        ended_behind_closed(&m, before);
        *m.slow_read.borrow_mut() = ms;
        let began = *m.now.borrow();
        let r = delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap();
        (
            r["deleted"].clone(),
            (*m.now.borrow() - began).num_seconds(),
        )
    };
    // the time is up before the first that may go
    assert_eq!(run(4, 1000), (json!(["b"]), 5));
    // nothing to delete in twice the time: the next run tries again
    assert_eq!(run(100, 1000), (json!([]), 2 * WORK_SECONDS));
}

#[test]
fn every_ended_status_is_deleted() {
    let m = Mock::new();
    let (c, done) = connected(&m);
    let next = |m: &Mock| {
        let r = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap();
        r["signIn"].as_str().unwrap().to_string()
    };
    let expired = next(&m);
    m.later(MAX_PENDING_MINUTES + 1);
    expire_sign_ins(m.as_("system"), &json!({})).unwrap();
    let refused = next(&m);
    sign_in_start(m.as_("drone"), &json!({ "id": refused })).unwrap();
    sign_in_failed(m.as_("drone"), &json!({ "id": refused, "status": "abgelehnt", "error": { "class": "target", "code": "pz.account_mismatch" } })).unwrap();
    let cancelled = next(&m);
    cancel_sign_in(m.as_("anna"), &json!({ "id": cancelled })).unwrap();
    let mut all = vec![done, expired, refused, cancelled];
    let states: Vec<Value> = all.iter().map(|s| m.a(s, SIGNIN, "status")).collect();
    assert_eq!(
        json!(states),
        json!(["fertig", "abgelaufen", "abgelehnt", "abgebrochen"])
    );
    m.later(KEEP_ENDED_DAYS * 24 * 60 + 1);
    let r = delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap();
    let mut deleted: Vec<String> = serde_json::from_value(r["deleted"].clone()).unwrap();
    all.sort();
    deleted.sort();
    assert_eq!(deleted, all);
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("verbunden"));
}

#[test]
fn a_frozen_sign_in_is_left_out() {
    let m = Mock::new();
    let (_, si) = started(&m);
    m.later(KEEP_ENDED_DAYS * 24 * 60 + 1);
    let mut view = m.view(&si).unwrap();
    assert!(may_be_deleted(&view, m.now()));
    view["frozen"] = json!(true);
    assert!(!may_be_deleted(&view, m.now()));
}

#[test]
fn frozen_objects_do_not_stop_the_expiry() {
    let m = Mock::new();
    let (_, kept) = started(&m);
    let next = |a: &str| connect(m.as_("anna"), &cp(a)).unwrap();
    let (on_frozen, live) = (next("frost@firma.de"), next("live@firma.de"));
    let id = |v: &Value, k: &str| v[k].as_str().unwrap().to_string();
    let frost = id(&on_frozen, "connection");
    for x in [&kept, &frost] {
        m.objs.borrow_mut().get_mut(x).unwrap().frozen = true;
    }
    m.later(MAX_PENDING_MINUTES + 1);
    let r = expire_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r["skipped"], json!([]));
    assert_eq!(m.a(&kept, SIGNIN, "status"), json!("wartet"));
    assert_eq!(m.a(&frost, CONNECTION, "status"), json!("anmeldung"));
    // the connection of the frozen sign-in is free again, and a new sign-in there goes on
    let c = m.view(&kept).unwrap()["references"]["connection"][0].clone();
    let c = c.as_str().unwrap();
    assert_eq!(m.a(c, CONNECTION, "status"), json!("getrennt"));
    sign_in(m.as_("anna"), &json!({ "id": c })).unwrap();
    expire_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(m.a(c, CONNECTION, "status"), json!("anmeldung"));
    for v in [&on_frozen, &live] {
        assert_eq!(m.a(&id(v, "signIn"), SIGNIN, "status"), json!("abgelaufen"));
    }
    assert_eq!(
        m.a(&id(&live, "connection"), CONNECTION, "status"),
        json!("getrennt")
    );
}

#[test]
fn a_frozen_sign_in_does_not_hold_its_connection() {
    for removing in [false, true] {
        let m = Mock::new();
        let (c, si) = started(&m);
        m.objs.borrow_mut().get_mut(&si).unwrap().frozen = true;
        let end = if removing { remove } else { disconnect };
        end(m.as_("anna"), &json!({ "id": c })).unwrap();
        forgotten(m.as_("drone"), &json!({ "id": c })).unwrap();
        if removing {
            assert_eq!((m.count(CONNECTION), m.count(SIGNIN)), (0, 0));
        } else {
            assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
            assert_eq!(m.a(&si, SIGNIN, "status"), json!("wartet"));
        }
    }
    // ended ones that are frozen take no place in a run of the deletion
    let m = Mock::new();
    let (c, si) = started(&m);
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    m.objs.borrow_mut().get_mut(&si).unwrap().frozen = true;
    let next = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap()["signIn"].clone();
    cancel_sign_in(m.as_("anna"), &json!({ "id": next })).unwrap();
    m.later(KEEP_ENDED_DAYS * 24 * 60 + 1);
    let r = delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r["deleted"], json!([next]));
}

#[test]
fn an_administrator_removes_a_frozen_connection() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    expired(&m, &c);
    m.objs.borrow_mut().get_mut(&c).unwrap().frozen = true;
    assert_eq!(
        eid(&remove(m.as_("anna"), &json!({ "id": c })).unwrap_err()),
        "object.frozen"
    );
    assert_eq!(
        eid(&force_remove(m.as_("anna"), &json!({ "id": c })).unwrap_err()),
        "pz.not_found"
    );
    force_remove(m.as_("admin"), &json!({ "id": c })).unwrap();
    assert_eq!(m.count(CONNECTION), 0);
}

#[test]
fn frozen_settings_do_not_stop_the_drone() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    m.objs.borrow_mut().get_mut("cfg").unwrap().frozen = true;
    m.later(7 * 60);
    assert_eq!(beat(&m, json!([c])), json!([c]));
    m.later(7 * 60);
    assert_eq!(still(&m), json!([]));
}

#[test]
fn rate_limit_per_hour() {
    let m = Mock::new();
    let (c, si) = started(&m);
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    for _ in 1..MAX_SIGNINS_PER_HOUR {
        let si = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap()["signIn"]
            .as_str()
            .unwrap()
            .to_string();
        cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    }
    assert_eq!(
        eid(&sign_in(m.as_("anna"), &json!({ "id": c })).unwrap_err()),
        "pz.too_many_signins"
    );
    assert_eq!(
        eid(&connect(m.as_("anna"), &cp("x@firma.de")).unwrap_err()),
        "pz.too_many_signins"
    );
    m.later(61);
    sign_in(m.as_("anna"), &json!({ "id": c })).unwrap();
}

#[test]
fn check_write_only_for_the_carrier() {
    let m = Mock::new();
    assert!(
        check_write(
            m.as_("system"),
            &json!({ "type": CONNECTION, "on": "update" })
        )
        .is_ok()
    );
    assert_eq!(
        eid(&check_write(
            m.as_("admin"),
            &json!({ "type": CONNECTION, "on": "update" })
        )
        .unwrap_err()),
        "pz.write_via_operations"
    );
    assert_eq!(
        eid(&check_write(
            m.as_("anna"),
            &json!({ "type": CONNECTION, "on": "create" })
        )
        .unwrap_err()),
        "pz.write_via_operations"
    );
}

#[test]
fn set_drone_only_admin_and_drone_accounts() {
    let m = Mock::new();
    m.person("anna", "anna@firma.de");
    m.allow("anna", "r1");
    m.put("d2", "root", DRONE_ACCOUNT, json!({}));
    assert_eq!(
        eid(&set_drone(m.as_("anna"), &json!({ "account": "d2" })).unwrap_err()),
        "pz.admin_required"
    );
    assert_eq!(
        eid(&set_drone(m.as_("admin"), &json!({ "account": "anna" })).unwrap_err()),
        "pz.not_a_drone"
    );
    set_drone(m.as_("admin"), &json!({ "account": "d2" })).unwrap();
    let si = connect(m.as_("anna"), &cp("anna@firma.de")).unwrap()["signIn"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        eid(&sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap_err()),
        "pz.not_the_drone"
    );
    sign_in_start(m.as_("d2"), &json!({ "id": si })).unwrap();
}

#[test]
fn setup_is_idempotent_and_takes_over_old_connections() {
    let m = Mock::new();
    m.put(
        "old",
        "r1",
        CONNECTION,
        json!({ "address": "old@firma.de", "status": "verbunden", "generation": 1 }),
    );
    run_setup(&m);
    assert_eq!(m.count(CONFIG), 1);
    assert_eq!(
        m.a("old", CONNECTION, "importSince"),
        json!("2026-12-04T10:00:00Z")
    );
    assert_eq!(m.a("old", CONNECTION, "importState"), json!("aus"));
    m.later(10);
    m.objs.borrow_mut().remove("cfg");
    run_setup(&m);
    run_setup(&m);
    assert_eq!(m.count(CONFIG), 1);
    assert_eq!(
        m.a("old", CONNECTION, "importSince"),
        json!("2026-12-04T10:00:00Z")
    );
}

#[test]
fn sign_in_start_tells_the_drone_what_it_needs() {
    let m = Mock::new();
    let (_, si) = started(&m);
    let r = sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    assert_eq!(r["address"], json!("anna@firma.de"));
    assert_eq!(r["generation"], json!(0));
    assert_eq!(r["login"], json!("anna"));
    assert_eq!(r["owner"], json!("anna"));
    assert_eq!(r["roomName"], json!("Buchhaltung"));
}

/// From kernel 0.13.0-beta.5 a view shows the name of a room in `base:Structure`.
#[test]
fn sign_in_start_names_a_room_whose_name_is_in_its_structure() {
    let m = Mock::new();
    let (_, si) = started(&m);
    {
        let mut objs = m.objs.borrow_mut();
        let r = objs.get_mut("r1").unwrap();
        r.parts.insert(ROOM.into(), Default::default());
        let name = json!({ "name": "Buchhaltung" });
        r.parts
            .insert(STRUCTURE.into(), name.as_object().unwrap().clone());
    }
    let r = sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    assert_eq!(r["roomName"], json!("Buchhaltung"));
}

/// The room a placement rule added is not the one the drone names in the notice.
#[test]
fn sign_in_start_names_the_own_room_and_not_the_tray() {
    let m = Mock::new();
    let (c, si) = started(&m);
    m.objs.borrow_mut().get_mut(&c).unwrap().tray = Some("r2".into());
    assert_eq!(m.view(&c).unwrap()["room"], json!("r2"));
    let r = sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    assert_eq!(r["roomName"], json!("Buchhaltung"));
}

/// From `tasks` 0.9 a connection with an open task also lies in the tray of its assignee.
#[test]
fn own_room_is_not_one_a_placement_rule_added() {
    let v = json!({ "room": "tray", "rooms": ["tray", "r1"], "placements": [
        { "room": "tray", "origin": "rule" }, { "room": "r1", "origin": "own" }] });
    assert_eq!(own_room(&v), Some("r1"));
    assert_eq!(
        own_room(&json!({ "room": "r1", "rooms": ["r1"] })),
        Some("r1")
    );
    assert_eq!(own_room(&json!({ "room": null, "placements": [] })), None);
}

#[test]
fn mailbox_is_recorded_once() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    assert_eq!(
        eid(&mailbox_created(m.as_("anna"), &json!({ "id": c, "mailbox": "mb1" })).unwrap_err()),
        "pz.person_required".replace("person_required", "not_the_drone")
    );
    assert_eq!(
        eid(&mailbox_created(m.as_("drone"), &json!({ "id": c, "mailbox": "mb 1" })).unwrap_err()),
        "pz.bad_params"
    );
    mailbox_created(m.as_("drone"), &json!({ "id": c, "mailbox": "mb1" })).unwrap();
    mailbox_created(m.as_("drone"), &json!({ "id": c, "mailbox": "mb1" })).unwrap();
    assert_eq!(
        eid(&mailbox_created(m.as_("drone"), &json!({ "id": c, "mailbox": "mb2" })).unwrap_err()),
        "pz.mailbox_differs"
    );
    assert_eq!(m.a(&c, CONNECTION, "mailbox"), json!("mb1"));
}

#[test]
fn import_state_reports() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    import_state(m.as_("drone"), &json!({ "id": c, "state": "läuft" })).unwrap();
    assert_eq!(m.a(&c, CONNECTION, "importState"), json!("läuft"));
    import_state(
        m.as_("drone"),
        &json!({ "id": c, "state": "fehler", "error": { "class": "kernel", "code": "mail.x<y>" } }),
    )
    .unwrap();
    assert_eq!(
        m.a(&c, CONNECTION, "importError"),
        json!("{\"class\":\"kernel\",\"code\":\"mail.xy\"}")
    );
    assert_eq!(
        eid(&import_state(m.as_("drone"), &json!({ "id": c, "state": "aus" })).unwrap_err()),
        "pz.bad_params"
    );
    assert_eq!(
        eid(&import_state(m.as_("anna"), &json!({ "id": c, "state": "läuft" })).unwrap_err()),
        "pz.not_the_drone"
    );
}

#[test]
fn concurrent_cancel_and_done_do_not_both_win() {
    let m = Mock::new();
    let (c, si) = started(&m);
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    sign_in_code(
        m.as_("drone"),
        &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD" }),
    )
    .unwrap();
    let si2 = si.clone();
    *m.before_order.borrow_mut() = Some(Box::new(move |m: &Mock| {
        *m.me.borrow_mut() = "anna".into();
        cancel_sign_in(m, &json!({ "id": si2 })).unwrap();
        *m.me.borrow_mut() = "drone".into();
    }));
    let e = sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "aaaaaaaa-1111-2222-3333-444444444444", "oid": "o", "account": "anna@firma.de" })).unwrap_err();
    assert_eq!(eid(&e), "version.changed");
    assert_eq!(m.a(&c, CONNECTION, "status"), json!("getrennt"));
    assert_eq!(m.a(&si, SIGNIN, "status"), json!("abgebrochen"));
}

#[test]
fn connect_needs_a_named_drone_and_sets_owner_id() {
    let m = Mock::new();
    m.objs.borrow_mut().get_mut("cfg").unwrap().refs.clear();
    m.person("anna", "anna@firma.de");
    m.allow("anna", "r1");
    assert_eq!(
        eid(&connect(m.as_("anna"), &cp("anna@firma.de")).unwrap_err()),
        "pz.no_drone"
    );
    let m = Mock::new();
    let (c, _) = started(&m);
    assert_eq!(m.a(&c, CONNECTION, "ownerId"), json!("anna"));
}

#[test]
fn drone_is_no_admin_and_schedules_are_system_only() {
    let m = Mock::new();
    m.put("d2", "root", DRONE_ACCOUNT, json!({}));
    assert_eq!(
        eid(&set_drone(m.as_("drone"), &json!({ "account": "d2" })).unwrap_err()),
        "pz.person_required"
    );
    m.person("anna", "anna@firma.de");
    assert_eq!(
        eid(&expire_sign_ins(m.as_("anna"), &json!({})).unwrap_err()),
        "pz.system_only"
    );
    assert_eq!(
        eid(&setup(m.as_("anna"), &json!({})).unwrap_err()),
        "pz.system_only"
    );
}

#[test]
fn bad_tenant_or_oid_refused() {
    let m = Mock::new();
    let (_, si) = started(&m);
    sign_in_start(m.as_("drone"), &json!({ "id": si })).unwrap();
    sign_in_code(
        m.as_("drone"),
        &json!({ "id": si, "codeKind": "ms-devicelogin", "userCode": "ABCD" }),
    )
    .unwrap();
    assert_eq!(
        eid(&sign_in_done(
            m.as_("drone"),
            &json!({ "id": si, "msTenant": "common", "oid": "o", "account": "anna@firma.de" })
        )
        .unwrap_err()),
        "pz.bad_params"
    );
    assert_eq!(eid(&sign_in_done(m.as_("drone"), &json!({ "id": si, "msTenant": "aaaaaaaa-1111-2222-3333-444444444444", "oid": "o<x>", "account": "anna@firma.de" })).unwrap_err()), "pz.bad_params");
}

#[test]
fn owner_can_end_without_room_right() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    // anna verliert das Recht am Raum: trennen und entfernen gehen weiter, neu anmelden nicht
    m.connectors.borrow_mut().retain(|(w, _)| w != "anna");
    assert_eq!(
        eid(&sign_in(m.as_("anna"), &json!({ "id": c })).unwrap_err()),
        "pz.not_found"
    );
    disconnect(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert_eq!(m.a(&c, FORGET, "then"), json!("keep"));
    remove(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert_eq!(m.a(&c, FORGET, "then"), json!("delete"));
}

/// Runs `setup` as the kernel does: again with the state it handed on, until it is through.
fn run_setup(m: &Mock) -> (Value, usize) {
    let mut params = json!({});
    for sections in 1..100 {
        let out = setup(m.as_("system"), &params).unwrap();
        if out.get("more") != Some(&json!(true)) {
            return (out, sections);
        }
        params = json!({ "state": out["state"], "section": sections });
    }
    panic!("setup does not end");
}

fn space(m: &Mock, n: usize, owner: Option<&str>) {
    let (s, r) = (format!("space{n:03}"), format!("own{n:03}"));
    m.put(&r, "modroom", ROOM, json!({ "name": "Postzugang" }));
    m.put(&s, &r, SPACE, json!({}));
    let mut objs = m.objs.borrow_mut();
    let refs = &mut objs.get_mut(&s).unwrap().refs;
    refs.push(("postzugang:Space.room".into(), s.clone(), r));
    if let Some(o) = owner {
        refs.push(("postzugang:Space.owner".into(), s, o.into()));
    }
}

#[test]
fn the_owner_is_assigned_once_at_the_own_room() {
    let m = Mock::new();
    let (c, si) = started(&m);
    let own = m.view(&si).unwrap()["room"].as_str().unwrap().to_string();
    {
        let made = m.assigned.borrow();
        assert_eq!(made.len(), 1);
        assert_eq!(made[0][0]["room"], json!(own));
        assert_eq!(
            made[0][0]["types"],
            json!({ "base:Assignment": { "profile": "postzugang:owner" } })
        );
        assert_eq!(made[0][1]["to"], json!("anna"));
    }
    // another connection and a new sign-in find it
    connect(m.as_("anna"), &cp("zwei@firma.de")).unwrap();
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    sign_in(m.as_("anna"), &json!({ "id": c })).unwrap();
    assert_eq!(m.assigned.borrow().len(), 1);
}

#[test]
fn an_assignment_elsewhere_or_with_a_mask_does_not_count() {
    let m = Mock::new();
    m.person("anna", "anna@firma.de");
    space(&m, 1, Some("anna"));
    for (id, room, attrs) in [
        ("a1", "r1", json!({ "profile": OWNER_PROFILE })),
        ("a2", "own001", json!({ "profile": "postzugang:connector" })),
        (
            "a3",
            "own001",
            json!({ "profile": OWNER_PROFILE, "mask": "read" }),
        ),
    ] {
        m.put(id, room, ASSIGNMENT, attrs);
        m.objs.borrow_mut().get_mut(id).unwrap().refs.push((
            "base:Assignment.holder".into(),
            id.into(),
            "anna".into(),
        ));
    }
    let (out, _) = run_setup(&m);
    assert_eq!(out["created"], json!(1));
    // the others stay as they are
    assert_eq!(m.count(ASSIGNMENT), 4);
}

#[test]
fn setup_works_in_sections_and_leaves_out_broken_spaces() {
    let m = Mock::new();
    for n in 0..120 {
        let who = format!("p{n:03}");
        m.person(&who, "x@firma.de");
        space(&m, n, Some(&who));
        m.put(
            &format!("conn{n:03}"),
            "r1",
            CONNECTION,
            json!({ "address": format!("a{n}@firma.de"), "status": "getrennt" }),
        );
    }
    space(&m, 200, None);
    m.person("gone", "gone@firma.de");
    m.attach("gone", ACCOUNT, json!({ "deactivated": true }));
    space(&m, 201, Some("gone"));
    let (out, sections) = run_setup(&m);
    assert_eq!(
        out,
        json!({ "config": "cfg", "created": 120, "skipped": 2 })
    );
    // 120 connections by 20, 122 spaces by 50, one round for the sign-ins
    assert_eq!(sections, 10);
    assert_eq!(
        m.a("conn119", CONNECTION, "importSince"),
        json!("2026-12-04T10:00:00Z")
    );
    // a second run changes nothing
    let (out, _) = run_setup(&m);
    assert_eq!(out, json!({ "config": "cfg", "created": 0, "skipped": 2 }));
    assert_eq!(m.assigned.borrow().len(), 120);
}

/// `n` connections whose sign-in ran out before the module knew tasks.
fn expired_without_task(m: &Mock, n: usize) {
    for i in 0..n {
        m.put(
            &format!("conn{i:03}"),
            "r1",
            CONNECTION,
            json!({ "address": format!("a{i}@firma.de"), "status": "abgelaufen" }),
        );
    }
}

#[test]
fn on_a_busy_host_a_section_ends_before_the_time_limit_and_no_connection_is_left_out() {
    let m = Mock::new();
    expired_without_task(&m, 45);
    *m.slow.borrow_mut() = 900;
    let mut params = json!({});
    let mut sections = 0;
    loop {
        let before = *m.now.borrow();
        let out = setup(m.as_("system"), &params).unwrap();
        sections += 1;
        assert!(*m.now.borrow() - before < Duration::seconds(5));
        if out.get("more") != Some(&json!(true)) {
            break;
        }
        params = json!({ "state": out["state"], "section": sections });
        assert!(sections < 100);
    }
    // four connections of 900 ms each, then the round is over
    assert_eq!(sections, 14);
    for i in 0..45 {
        let c = format!("conn{i:03}");
        assert!(!m.a(&c, CONNECTION, "importSince").is_null(), "{c}");
        assert!(part(&m.view(&c).unwrap(), "tasks:Task").is_some(), "{c}");
    }
    // nothing is left to do
    *m.slow.borrow_mut() = 0;
    let run = check_tasks(m.as_("system"), &json!({})).unwrap();
    assert_eq!(run["changed"], json!([]));
}

#[test]
fn on_a_busy_host_check_tasks_leaves_the_rest_to_the_next_run() {
    let m = Mock::new();
    expired_without_task(&m, 10);
    *m.slow.borrow_mut() = 900;
    let run = |m: &Mock| {
        let out = check_tasks(m.as_("system"), &json!({})).unwrap();
        out["changed"].as_array().unwrap().len()
    };
    assert_eq!([run(&m), run(&m), run(&m), run(&m)], [4, 4, 2, 0]);
}

#[test]
fn no_connection_in_a_module_room_or_the_room_of_someone_else() {
    let m = Mock::new();
    let (_, si) = started(&m);
    let annas = m.view(&si).unwrap()["room"].as_str().unwrap().to_string();
    m.attach("r2", REGISTERED, json!({ "key": "mail:mail" }));
    m.person("ben", "ben@firma.de");
    for room in ["r2", annas.as_str()] {
        m.allow("ben", room);
        let mut p = cp("ben@firma.de");
        p["room"] = json!(room);
        assert_eq!(eid(&connect(m.as_("ben"), &p).unwrap_err()), "pz.bad_room");
    }
    // the own room is fine
    m.allow("anna", &annas);
    let mut p = cp("drei@firma.de");
    p["room"] = json!(annas);
    connect(m.as_("anna"), &p).unwrap();
}

/// A person's space, connection and sign-in as 0.7 left them: with references to the account.
fn before_plain_ids(m: &Mock) -> (String, String, String) {
    let (c, si) = started(m);
    let s = space_of(m, "anna").unwrap().unwrap();
    let mut objs = m.objs.borrow_mut();
    for (id, t, name, end) in [
        (&s, SPACE, "ownerId", "owner"),
        (&si, SIGNIN, "requestedById", "requestedBy"),
        (&c, CONNECTION, "", "owner"),
    ] {
        let o = objs.get_mut(id).unwrap();
        o.parts.get_mut(t).unwrap().remove(name);
        o.refs
            .push((format!("{t}.{end}"), id.clone(), "anna".into()));
    }
    drop(objs);
    (s, c, si)
}

/// Every link from an object of the module to this account.
fn links_to(m: &Mock, account: &str) -> Vec<String> {
    m.objs
        .borrow()
        .values()
        .flat_map(|o| o.refs.clone())
        .filter(|(r, _, to)| to == account && r.starts_with("postzugang:"))
        .map(|(r, _, _)| r)
        .collect()
}

#[test]
fn nothing_new_holds_the_account_of_a_person() {
    let m = Mock::new();
    let (c, si) = started(&m);
    assert_eq!(links_to(&m, "anna"), Vec::<String>::new());
    assert_eq!(m.a(&c, CONNECTION, "ownerId"), json!("anna"));
    assert_eq!(m.a(&si, SIGNIN, "requestedById"), json!("anna"));
}

#[test]
fn setup_turns_references_to_persons_into_ids() {
    let m = Mock::new();
    let (s, c, si) = before_plain_ids(&m);
    assert_eq!(links_to(&m, "anna").len(), 3);
    let (out, _) = run_setup(&m);
    assert_eq!(out["skipped"], json!(0));
    assert_eq!(links_to(&m, "anna"), Vec::<String>::new());
    assert_eq!(m.a(&s, SPACE, "ownerId"), json!("anna"));
    assert_eq!(m.a(&c, CONNECTION, "ownerId"), json!("anna"));
    assert_eq!(m.a(&si, SIGNIN, "requestedById"), json!("anna"));
    // a second run changes nothing
    let versions = |m: &Mock| -> Vec<i64> { m.objs.borrow().values().map(|o| o.version).collect() };
    let before = versions(&m);
    run_setup(&m);
    assert_eq!(versions(&m), before);
}

#[test]
fn a_person_goes_on_before_setup_came_to_her_objects() {
    let m = Mock::new();
    let (_, c, si) = before_plain_ids(&m);
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    sign_in(m.as_("anna"), &json!({ "id": c })).unwrap();
    // no second space
    assert_eq!(m.count(SPACE), 1);
}

#[test]
fn setup_leaves_out_the_space_of_a_deleted_account() {
    let m = Mock::new();
    started(&m);
    m.objs.borrow_mut().remove("anna");
    let (out, _) = run_setup(&m);
    assert_eq!(out["skipped"], json!(1));
    assert_eq!(out["created"], json!(0));
}

#[test]
fn two_first_calls_at_once_make_one_space() {
    let m = Mock::new();
    m.person("anna", "anna@firma.de");
    m.allow("anna", "r1");
    *m.before_order.borrow_mut() = Some(Box::new(|m| {
        m.put("other", "modroom", SPACE, json!({ "ownerId": "anna" }));
    }));
    let e = connect(m.as_("anna"), &cp("eins@firma.de")).unwrap_err();
    assert_eq!(eid(&e), "pz.busy");
    assert!(e.contains("\"attribute\":\"ownerId\""), "{e}");
    assert_eq!(m.count(SPACE), 1);
}

#[test]
fn two_calls_replace_the_same_connection_at_once() {
    let m = Mock::new();
    let (c, si) = started(&m);
    cancel_sign_in(m.as_("anna"), &json!({ "id": si })).unwrap();
    let address = m.a(&c, CONNECTION, "address");
    let old = c.clone();
    *m.before_order.borrow_mut() = Some(Box::new(move |m| {
        m.objs.borrow_mut().remove(&old);
    }));
    let e = connect(m.as_("anna"), &cp(address.as_str().unwrap())).unwrap_err();
    assert_eq!(eid(&e), "pz.busy", "{e}");
    assert!(!e.contains(&c), "names a connection of others: {e}");
    // the kernel names an object that is gone; only one this order replaces is a race
    let gone = |id: &str| error_status("object.not_found", "", json!({ "id": id }), 404);
    let replaced = [si, c.clone()];
    assert_eq!(eid(&or_replaced(gone(&c), &replaced)), "pz.busy");
    assert_eq!(
        eid(&or_replaced(gone("room"), &replaced)),
        "object.not_found"
    );
    let changed = error_status("version.changed", "", json!({ "id": c }), 409);
    assert_eq!(eid(&or_replaced(changed, &[])), "version.changed");
}

#[test]
fn a_frozen_object_keeps_its_reference_and_is_still_found() {
    let m = Mock::new();
    let (_, _, si) = before_plain_ids(&m);
    let mut view = m.view(&si).unwrap();
    assert_eq!(plain_person_ops(&view, &si, SIGNIN).len(), 2);
    view["frozen"] = json!(true);
    assert!(plain_person_ops(&view, &si, SIGNIN).is_empty());
    assert_eq!(person_of(&view, SIGNIN).as_deref(), Some("anna"));
}

#[test]
fn setup_passes_by_frozen_objects() {
    let m = Mock::new();
    m.person("anna", "anna@firma.de");
    // none has an `importSince`: every one would be written
    for (id, st) in [
        ("f1", "abgelaufen"),
        ("f2", "verbunden"),
        ("f3", "trennen"),
        ("f4", "getrennt"),
        ("live", "abgelaufen"),
    ] {
        m.put(
            id,
            "r1",
            CONNECTION,
            json!({ "address": format!("{id}@firma.de"), "ownerId": "anna", "status": st }),
        );
        let mut objs = m.objs.borrow_mut();
        let o = objs.get_mut(id).unwrap();
        o.refs.push((
            "postzugang:Connection.owner".into(),
            id.into(),
            "anna".into(),
        ));
        o.frozen = id != "live";
    }
    for (id, t, end) in [
        ("fs", SPACE, "postzugang:Space.owner"),
        ("fi", SIGNIN, "postzugang:SignIn.requestedBy"),
    ] {
        m.put(id, "modroom", t, json!({}));
        let mut objs = m.objs.borrow_mut();
        let o = objs.get_mut(id).unwrap();
        o.refs.push((end.into(), id.into(), "anna".into()));
        o.frozen = true;
    }
    m.objs.borrow_mut().get_mut("cfg").unwrap().frozen = true;
    run_setup(&m);
    check_tasks(m.as_("system"), &json!({})).unwrap();
    for id in ["f1", "f2", "f3", "f4", "fs", "fi", "cfg"] {
        let o = m.objs.borrow().get(id).cloned().unwrap();
        assert_eq!((o.version, o.parts.len(), o.refs.len()), (0, 1, 1), "{id}");
    }
    assert!(part(&m.view("live").unwrap(), TASK).is_some());
}

/// An object of another module that points at `to`.
fn points_at(m: &Mock, reference: &str, to: &str) {
    m.put("p1", "projects", "projects:Project", json!({}));
    m.objs.borrow_mut().get_mut("p1").unwrap().refs =
        vec![(reference.into(), "p1".into(), to.into())];
}

#[test]
fn a_connection_others_point_at_is_not_removed() {
    let refused = |e: String| {
        let e: Value = serde_json::from_str(&e).unwrap();
        assert_eq!(e["error_id"], "pz.referenced");
        assert_eq!(e["params"]["fields"], json!(["projects:Project.mailbox"]));
        assert!(!e.to_string().contains("p1"), "names no object");
    };
    // the kernel takes back the writes of an operation that fails; the mock does not
    for sign_in_too in [false, true] {
        let m = Mock::new();
        let (c, si) = connected(&m);
        points_at(
            &m,
            "projects:Project.mailbox",
            if sign_in_too { &si } else { &c },
        );
        disconnect(m.as_("anna"), &json!({ "id": c })).unwrap();
        refused(remove(m.as_("anna"), &json!({ "id": c })).unwrap_err());
    }
    let m = Mock::new();
    let (c, _) = connected(&m);
    points_at(&m, "projects:Project.mailbox", &c);
    m.objs.borrow_mut().get_mut(&c).unwrap().frozen = true;
    refused(force_remove(m.as_("admin"), &json!({ "id": c })).unwrap_err());
    // a frozen object shows the connection as it was and holds nothing
    let m = Mock::new();
    let (c, _) = connected(&m);
    points_at(&m, "projects:Project.mailbox", &c);
    m.objs.borrow_mut().get_mut("p1").unwrap().frozen = true;
    remove(m.as_("anna"), &json!({ "id": c })).unwrap();
}

#[test]
fn a_subtask_of_the_task_does_not_keep_the_connection() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    connection_state(
        m.as_("drone"),
        &json!({ "id": c, "status": "abgelaufen", "error": { "class": "auth", "code": "x" } }),
    )
    .unwrap();
    assert_ne!(m.a(&c, TASK, "subject"), Value::Null);
    points_at(&m, "tasks:Task.parent", &c);
    remove(m.as_("anna"), &json!({ "id": c })).unwrap();
}

#[test]
fn an_ended_sign_in_somebody_points_at_does_not_hold_up_the_others() {
    let m = Mock::new();
    let (_, si) = connected(&m);
    points_at(&m, "tasks:Task.concerns", &si);
    m.later(40 * 24 * 60);
    let r = delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r["deleted"], json!([]));
    m.objs.borrow_mut().get_mut("p1").unwrap().refs.clear();
    let r = delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r["deleted"], json!([si]));
}

// ---------------------------------------------------------------------------------------------
// closed rooms (protected against writing, from kernel 0.13.0-beta.6 on)

/// ben starts a connection in r2; returns (connection, sign-in).
fn bens(m: &Mock) -> (String, String) {
    m.person("ben", "ben@firma.de");
    m.allow("ben", "r2");
    let mut p = cp("ben@firma.de");
    p["room"] = json!("r2");
    let r = connect(m.as_("ben"), &p).unwrap();
    let id = |k: &str| r[k].as_str().unwrap().to_string();
    (id("connection"), id("signIn"))
}

#[test]
fn a_closed_room_does_not_keep_other_sign_ins_from_expiring() {
    let m = Mock::new();
    let (ca, sa) = started(&m);
    let (cb, sb) = bens(&m);
    m.close("r1");
    m.later(35);
    let r = expire_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r, json!({ "expired": [sb], "skipped": [sa] }));
    assert_eq!(m.a(&cb, CONNECTION, "status"), json!("getrennt"));
    // both halves of the other one stay as they are
    assert_eq!(m.a(&sa, SIGNIN, "status"), json!("wartet"));
    assert_eq!(m.a(&ca, CONNECTION, "status"), json!("anmeldung"));
    m.closed.borrow_mut().clear();
    let r = expire_sign_ins(m.as_("system"), &json!({})).unwrap();
    assert_eq!(r, json!({ "expired": [sa], "skipped": [] }));
    assert_eq!(m.a(&ca, CONNECTION, "status"), json!("getrennt"));
}

/// The kernel takes the whole run back then: the run says so instead of naming what it ended.
#[test]
fn an_order_that_fails_fails_the_run() {
    let m = Mock::new();
    let (c, _) = started(&m);
    m.later(35);
    *m.before_order.borrow_mut() = Some(Box::new(move |m| {
        m.objs.borrow_mut().get_mut(&c).unwrap().version += 1;
    }));
    let e = expire_sign_ins(m.as_("system"), &json!({})).unwrap_err();
    assert_eq!(eid(&e), "version.changed");
}

#[test]
fn ended_sign_ins_in_a_closed_room_wait_for_their_deletion() {
    let m = Mock::new();
    let (_, sa) = started(&m);
    let (_, sb) = bens(&m);
    for (who, si) in [("anna", &sa), ("ben", &sb)] {
        cancel_sign_in(m.as_(who), &json!({ "id": si })).unwrap();
    }
    let room = m.view(&sa).unwrap()["room"].as_str().unwrap().to_string();
    m.close(&room);
    m.later(KEEP_ENDED_DAYS * 24 * 60 + 1);
    let run =
        |m: &Mock| delete_ended_sign_ins(m.as_("system"), &json!({})).unwrap()["deleted"].clone();
    assert_eq!(run(&m), json!([sb]));
    m.closed.borrow_mut().clear();
    assert_eq!(run(&m), json!([sa]));
}

#[test]
fn check_tasks_and_setup_leave_out_a_closed_room() {
    let m = Mock::new();
    expired_without_task(&m, 3);
    m.objs.borrow_mut().get_mut("conn001").unwrap().room = "r2".into();
    m.close("r2");
    let run = |m: &Mock| check_tasks(m.as_("system"), &json!({})).unwrap()["changed"].clone();
    assert_eq!(run(&m), json!(["conn000", "conn002"]));
    let (out, _) = run_setup(&m);
    assert_eq!(out["config"], json!("cfg"));
    assert!(m.a("conn001", CONNECTION, "importSince").is_null());
    m.closed.borrow_mut().clear();
    assert_eq!(run(&m), json!(["conn001"]));
}

#[test]
fn what_setup_left_in_a_closed_room_is_done_after_it_opens() {
    let m = Mock::new();
    let (_, c, _) = before_plain_ids(&m);
    let own = space_room_of(&m);
    m.close("r1");
    m.close(&own);
    run_setup(&m);
    assert_eq!(links_to(&m, "anna").len(), 3);
    let run = |m: &Mock| finish_setup(m.as_("system"), &json!({})).unwrap();
    assert_eq!(run(&m)["done"], json!(0));
    assert_eq!(links_to(&m, "anna").len(), 3);
    m.closed.borrow_mut().clear();
    run(&m);
    assert_eq!(links_to(&m, "anna"), Vec::<String>::new());
    assert_eq!(m.a(&c, CONNECTION, "ownerId"), json!("anna"));
    assert_eq!(
        eid(&finish_setup(m.as_("anna"), &json!({})).unwrap_err()),
        eid(&check_tasks(m.as_("anna"), &json!({})).unwrap_err())
    );
}

/// The room the space of a person lies in.
fn space_room_of(m: &Mock) -> String {
    let objs = m.objs.borrow();
    let space = objs.values().find(|o| o.parts.contains_key(SPACE));
    let sign_in = objs.values().find(|o| o.parts.contains_key(SIGNIN));
    assert_eq!(space.unwrap().room, sign_in.unwrap().room);
    sign_in.unwrap().room.clone()
}

#[test]
fn setup_leaves_out_a_space_in_a_closed_room() {
    let m = Mock::new();
    let (_, si) = started(&m);
    let room = m.view(&si).unwrap()["room"].as_str().unwrap().to_string();
    m.close(&room);
    let (out, _) = run_setup(&m);
    assert_eq!(out["skipped"], json!(1));
}

#[test]
fn who_reads_a_connection_in_a_closed_room_is_not_told_it_is_missing() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    m.close("r1");
    let e = sign_in(m.as_("anna"), &json!({ "id": c })).unwrap_err();
    assert_eq!(eid(&e), "room.protected");
    m.person("eve", "eve@firma.de");
    let e = sign_in(m.as_("eve"), &json!({ "id": c })).unwrap_err();
    assert_eq!(eid(&e), "pz.not_found");
    let mut p = cp("zwei@firma.de");
    p["room"] = json!("r1");
    let e = connect(m.as_("anna"), &p).unwrap_err();
    assert_eq!(eid(&e), "room.protected");
    // nobody learns from it that a room is closed which they do not see
    let e = connect(m.as_("eve"), &p).unwrap_err();
    assert_eq!(eid(&e), "pz.not_allowed");
    // open again, but without the right in it
    m.closed.borrow_mut().clear();
    let e = connect(m.as_("eve"), &p).unwrap_err();
    assert_eq!(eid(&e), "pz.not_allowed");
}

#[test]
fn a_connection_in_a_closed_room_is_no_standstill_and_hides_no_other() {
    let m = Mock::new();
    run_setup(&m);
    let (ca, _) = connected(&m);
    m.put(
        "zconn",
        "r2",
        CONNECTION,
        json!({ "address": "z@firma.de", "status": "verbunden" }),
    );
    let ok = m.a(&ca, FETCH_CHECK, "okAt");
    m.attach("zconn", FETCH_CHECK, json!({ "okAt": ok }));
    m.close("r1");
    beat(&m, json!([]));
    for _ in 0..7 {
        m.later(60);
        beat(&m, json!([]));
        if still(&m) != json!([]) {
            break;
        }
    }
    assert!(m.view("zconn").unwrap().to_string().contains(FETCH_FAILURE));
    assert!(!m.view(&ca).unwrap().to_string().contains(FETCH_FAILURE));
}

/// Nobody can note the drone's word on the settings then: its silence is none.
#[test]
fn a_closed_module_room_is_no_silence_of_the_drone() {
    let m = Mock::new();
    run_setup(&m);
    connected(&m);
    beat(&m, json!([]));
    assert_eq!(still(&m), json!([]));
    let room = m.view("cfg").unwrap()["room"].as_str().unwrap().to_string();
    m.close(&room);
    for _ in 0..10 {
        m.later(60);
        assert_eq!(still(&m), json!([]));
    }
    // opened: the drone gets its time first
    m.closed.borrow_mut().clear();
    assert_eq!(still(&m), json!([]));
}

#[test]
fn who_reads_a_connection_but_may_not_end_it_is_told_so() {
    let m = Mock::new();
    let (c, _) = connected(&m);
    m.person("ben", "ben@firma.de");
    m.allow("ben", "r1");
    m.close("r1");
    for end in [disconnect, remove] {
        let e = end(m.as_("ben"), &json!({ "id": c })).unwrap_err();
        assert_eq!(eid(&e), "room.protected");
        // whoever connected it gets as far as the room
        let e = end(m.as_("anna"), &json!({ "id": c })).unwrap_err();
        assert_eq!(eid(&e), "room.protected");
    }
}
