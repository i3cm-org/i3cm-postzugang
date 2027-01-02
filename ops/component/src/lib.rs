//! The postzugang module's code as a WebAssembly component (world `i3cm:module`): dispatches
//! operations by name to `postzugang-logic`, with the kernel's connection as host. Parameters
//! that are not JSON count as none.

wit_bindgen::generate!({ path: "../wit", world: "module" });

use serde_json::Value;

struct Postzugang;

struct Kernel<'a>(&'a Connection);

const CARRIER: &str = "postzugang:system";
const ASSIGNER: &str = "postzugang:assigner";

fn parse(text: String) -> Result<Value, String> {
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

impl postzugang_logic::Host for Kernel<'_> {
    fn me(&self) -> Result<String, String> {
        Ok(self.0.me())
    }

    fn is_system(&self) -> Result<bool, String> {
        Ok(self.0.me() == self.0.impersonate(CARRIER)?.me())
    }

    fn may(&self, id: &str, art: &str) -> Result<bool, String> {
        self.0.may(id, art, None)
    }

    fn may_as_system(&self, id: &str, art: &str) -> Result<bool, String> {
        self.0.impersonate(CARRIER)?.may(id, art, None)
    }

    fn rooms(&self) -> Result<Value, String> {
        parse(self.0.rooms()?)
    }

    fn get_as_system(&self, id: &str) -> Result<Value, String> {
        parse(self.0.impersonate(CARRIER)?.get(id)?)
    }

    fn query_as_system(&self, type_: &str, filter: &Value) -> Result<Value, String> {
        parse(
            self.0
                .impersonate(CARRIER)?
                .query(type_, &filter.to_string())?,
        )
    }

    fn ends_as_system(&self, id: &str, end: &str) -> Result<Vec<String>, String> {
        let sys = self.0.impersonate(CARRIER)?;
        let mut out = Vec::new();
        let mut offset = 0u32;
        loop {
            let page: Vec<String> = serde_json::from_str(&sys.ends(id, end, offset, 500)?)
                .map_err(|e| e.to_string())?;
            // a page may be short: the kernel leaves out what the carrier does not read
            // (500 unreadable ones in a row would end the search too early)
            if page.is_empty() || offset >= 20_000 {
                break;
            }
            out.extend(page);
            offset += 500;
        }
        Ok(out)
    }

    fn order_as_system(&self, ops: &Value) -> Result<Value, String> {
        parse(self.0.impersonate(CARRIER)?.order(&ops.to_string())?)
    }

    fn order_as_assigner(&self, ops: &Value) -> Result<Value, String> {
        parse(self.0.impersonate(ASSIGNER)?.order(&ops.to_string())?)
    }

    fn call_as_system(&self, op: &str, params: &Value) -> Result<Value, String> {
        parse(self.0.impersonate(CARRIER)?.call(op, &params.to_string())?)
    }

    fn fail_as_system(&self, id: &str, request: &Value) -> Result<Value, String> {
        parse(
            self.0
                .impersonate(CARRIER)?
                .fail(id, &request.to_string())?,
        )
    }

    fn blockers_as_system(&self, ids: &[String]) -> Result<Value, String> {
        parse(self.0.impersonate(CARRIER)?.blockers(ids)?)
    }

    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }
}

impl Guest for Postzugang {
    fn run(conn: &Connection, op: String, params: String) -> Result<String, String> {
        let params: Value = serde_json::from_str(&params).unwrap_or(Value::Null);
        postzugang_logic::run(&Kernel(conn), &op, &params).map(|v| v.to_string())
    }
}

export!(Postzugang);
