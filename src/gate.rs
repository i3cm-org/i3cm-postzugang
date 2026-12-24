//! Checks before and during work whether the drone's account holds the profiles it needs. A missing
//! profile shows nowhere else: a lock by filter and a list then just find nothing. The kernel names
//! the profiles of the account that asks (`GET /v1/drones/me`), not the rooms they are assigned at.

use std::time::Duration;

use serde_json::Value;

use crate::fetch::KernError;

pub const SIGNER: &str = "postzugang:signer";
pub const FETCHER: &str = "mail:fetcher";
pub const DEPOSITOR: &str = "mail-imap-proposal:depositor";

/// Time between two checks while everything is in place.
pub const CHECK_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Gate {
    /// Every profile is there.
    Ready,
    /// Every profile is there, but the configuration of the drone says `paused`: nothing is fetched
    /// or deposited; sign-ins and the dropping of tokens go on.
    Paused,
    /// Nothing is signed in, fetched or deposited until a check passes; `forget`: the drone still
    /// drops the tokens of connections that end; `paused` as the kernel says it.
    Halted {
        why: String,
        forget: bool,
        paused: bool,
    },
    /// The kernel did not answer; says nothing about the profiles.
    Unknown(String),
}

/// Reads the answer of `GET /v1/drones/me`.
pub fn decide(answer: Result<Value, KernError>, deposit: bool) -> Gate {
    let halted = |why: String| Gate::Halted {
        why,
        forget: false,
        paused: false,
    };
    let v = match answer {
        Ok(v) => v,
        Err(KernError::Infra(e)) => return Gate::Unknown(e),
        Err(KernError::Auth(e)) => {
            return halted(format!(
                "pz.auth: the kernel refuses the token of the drone ({e}); give it a new token and restart it"
            ))
        }
        Err(KernError::Refused(id, _)) => {
            return halted(format!(
                "pz.check_failed: {id}; the account of the drone must be a drone account"
            ))
        }
    };
    let Some(held) = v.get("profiles").and_then(Value::as_array) else {
        return halted("pz.check_failed: the kernel names no profiles".into());
    };
    let holds = |p: &str| held.iter().any(|h| h.as_str() == Some(p));
    let mut need = vec![SIGNER, FETCHER];
    if deposit {
        need.push(DEPOSITOR);
    }
    need.retain(|p| !holds(p));
    // a kernel before 0.13 does not name the switch: not paused
    let paused = v.pointer("/config/paused").and_then(Value::as_bool) == Some(true);
    if need.is_empty() {
        return if paused { Gate::Paused } else { Gate::Ready };
    }
    Gate::Halted {
        why: format!(
            "pz.profile_missing: {}; an administrator assigns it to the account of the drone, without a room",
            need.join(", ")
        ),
        forget: holds(SIGNER),
        paused,
    }
}

/// Time until the next check after `failed` checks in a row did not pass.
pub fn next_check(failed: u32) -> Duration {
    match failed {
        0 => CHECK_EVERY,
        1 => Duration::from_secs(60),
        2 => Duration::from_secs(120),
        3 => Duration::from_secs(300),
        _ => Duration::from_secs(600),
    }
}

/// `PZ_DEPOSIT`: empty deposits drafts, `off` does not; anything else is an error.
pub fn deposit_setting(value: &str) -> Result<bool, String> {
    match value {
        "" => Ok(true),
        "off" => Ok(false),
        _ => Err("PZ_DEPOSIT is either empty or `off`".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn with(profiles: &[&str]) -> Result<Value, KernError> {
        Ok(json!({ "profiles": profiles }))
    }

    #[test]
    fn all_profiles_are_needed_the_depositor_only_for_deposits() {
        let all = [SIGNER, FETCHER, DEPOSITOR, "x:other"];
        assert_eq!(decide(with(&all), true), Gate::Ready);
        assert_eq!(decide(with(&[SIGNER, FETCHER]), false), Gate::Ready);
        for missing in [SIGNER, FETCHER, DEPOSITOR] {
            let held: Vec<&str> = all.iter().copied().filter(|p| *p != missing).collect();
            let Gate::Halted { why, forget, .. } = decide(with(&held), true) else {
                panic!("{missing}")
            };
            assert!(why.starts_with("pz.profile_missing: "));
            for p in [SIGNER, FETCHER, DEPOSITOR] {
                assert_eq!(why.contains(p), p == missing, "{why}");
            }
            // dropping tokens needs the signer only
            assert_eq!(forget, missing != SIGNER);
        }
    }

    #[test]
    fn the_switch_pauses_only_a_drone_that_could_work() {
        let all = [SIGNER, FETCHER, DEPOSITOR];
        let me = |held: &[&str], config: Value| Ok(json!({"profiles": held, "config": config}));
        assert_eq!(
            decide(me(&all, json!({"paused": true})), true),
            Gate::Paused
        );
        for config in [Value::Null, json!({}), json!({"paused": false})] {
            assert_eq!(decide(me(&all, config), true), Gate::Ready);
        }
        assert!(matches!(
            decide(me(&[SIGNER], json!({"paused": true})), true),
            Gate::Halted {
                forget: true,
                paused: true,
                ..
            }
        ));
    }

    #[test]
    fn other_answers() {
        assert_eq!(
            decide(
                Err(KernError::Infra("Kern 503: tenant.syncing".into())),
                true
            ),
            Gate::Unknown("Kern 503: tenant.syncing".into())
        );
        for (answer, code) in [
            (Err(KernError::Auth("Kern 401".into())), "pz.auth"),
            (
                Err(KernError::Refused("drone.not_a_drone".into(), Value::Null)),
                "pz.check_failed: drone.not_a_drone",
            ),
            (Ok(json!({})), "pz.check_failed"),
        ] {
            let Gate::Halted { why, forget, .. } = decide(answer, true) else {
                panic!("{code}")
            };
            assert!(why.starts_with(code), "{why}");
            assert!(!forget);
        }
    }

    #[test]
    fn settings_and_pauses() {
        assert_eq!(deposit_setting(""), Ok(true));
        assert_eq!(deposit_setting("off"), Ok(false));
        assert!(deposit_setting("both").is_err());
        let secs: Vec<u64> = (0..6).map(|n| next_check(n).as_secs()).collect();
        assert_eq!(secs, [60, 60, 120, 300, 600, 600]);
    }
}
