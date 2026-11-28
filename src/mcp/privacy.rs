use crate::settings;
use regex::{Captures, Regex};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{
        Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
};

const DOMAIN: &str = "hidden.invalid";
const MIN_LEN: usize = 4;

struct State {
    salt: String,
    forward: HashMap<String, String>,
    back: HashMap<String, String>,
    users: HashMap<String, i64>,
    names: Option<Regex>,
    primed: bool,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Learning people only happens while privacy mode is on.
pub fn set_active(on: bool) {
    ACTIVE.store(on, SeqCst);
}

fn state() -> MutexGuard<'static, State> {
    STATE
        .get_or_init(|| {
            Mutex::new(State {
                salt: String::new(),
                forward: HashMap::new(),
                back: HashMap::new(),
                users: HashMap::new(),
                names: None,
                primed: false,
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn email_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}").unwrap()
    })
}

fn alias_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:user|customer|email)-[0-9a-f]{8}(?:@hidden\.invalid)?").unwrap()
    })
}

// FNV-1a keeps aliases stable across Rust versions; the secret salt keeps them unguessable.
fn digest(salt: &str, key: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in salt.bytes().chain([0]).chain(key.bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", h >> 32)
}

impl State {
    fn salt(&mut self) -> &str {
        if self.salt.is_empty() {
            self.salt = settings::read("mcp-salt").unwrap_or_default();
            if self.salt.len() < 32 {
                let mut bytes = [0u8; 16];
                getrandom::fill(&mut bytes).expect("system random source");
                self.salt = bytes.iter().map(|b| format!("{b:02x}")).collect();
                if !cfg!(test) {
                    settings::write("mcp-salt", &self.salt, true);
                }
            }
        }
        &self.salt
    }

    fn alias(&mut self, kind: &str, key: &str) -> String {
        format!("{kind}-{}", digest(self.salt(), &format!("{kind}:{key}")))
    }

    fn register(&mut self, real: &str, alias: &str) {
        let real = real.trim();
        if real.chars().count() < MIN_LEN {
            return;
        }
        let lower = real.to_lowercase();
        if self.forward.insert(lower, alias.to_string()).is_none() {
            self.names = None;
        }
        self.back
            .entry(alias.to_lowercase())
            .or_insert_with(|| real.to_string());
    }

    fn names(&mut self) -> Option<Regex> {
        if self.names.is_none() && !self.forward.is_empty() {
            let mut keys: Vec<&String> = self.forward.keys().collect();
            keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
            let parts: Vec<String> = keys.iter().map(|k| regex::escape(k)).collect();
            self.names = Regex::new(&format!(r"(?i)\b(?:{})\b", parts.join("|"))).ok();
        }
        self.names.clone()
    }
}

pub fn reset() {
    let mut s = state();
    let salt = std::mem::take(&mut s.salt);
    *s = State {
        salt,
        forward: HashMap::new(),
        back: HashMap::new(),
        users: HashMap::new(),
        names: None,
        primed: false,
    };
}

pub fn needs_prime() -> bool {
    !state().primed
}

pub fn mark_primed() {
    state().primed = true;
}

/// Remembers a colleague so their name, login and email all map to one stand-in.
pub fn learn_person(id: i64, name: &str, login: &str, email: &str) {
    if !ACTIVE.load(SeqCst) {
        return;
    }
    let mut s = state();
    let alias = s.alias("user", &id.to_string());
    s.register(name, &alias);
    s.register(login, &format!("{alias}@{DOMAIN}"));
    s.register(email, &format!("{alias}@{DOMAIN}"));
    if name.trim().chars().count() >= MIN_LEN {
        s.users.insert(name.trim().to_lowercase(), id);
    }
}

pub fn learn_customer(id: i64, name: &str) {
    if !ACTIVE.load(SeqCst) {
        return;
    }
    let mut s = state();
    let alias = s.alias("customer", &id.to_string());
    s.register(name, &alias);
}

pub fn user_id_by_name(name: &str) -> Option<i64> {
    state().users.get(&name.trim().to_lowercase()).copied()
}

/// Replaces known people and any email address in a string with stand-ins.
pub fn scrub_text(text: &str) -> String {
    let mut s = state();
    let mut out = match s.names() {
        Some(re) => re
            .replace_all(text, |c: &Captures| {
                s.forward
                    .get(&c[0].to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| c[0].to_string())
            })
            .into_owned(),
        None => text.to_string(),
    };
    if out.contains('@') {
        out = email_re()
            .replace_all(&out, |c: &Captures| {
                let found = c[0].to_string();
                if found.to_lowercase().ends_with(&format!("@{DOMAIN}")) {
                    return found;
                }
                let alias = format!("{}@{DOMAIN}", s.alias("email", &found.to_lowercase()));
                s.register(&found, &alias);
                alias
            })
            .into_owned();
    }
    out
}

pub fn scrub(value: &mut Value) {
    walk(value, &scrub_text);
}

/// Turns stand-ins an agent sends back into the real values.
pub fn restore_text(text: &str) -> String {
    let s = state();
    alias_re()
        .replace_all(text, |c: &Captures| {
            s.back
                .get(&c[0].to_lowercase())
                .cloned()
                .unwrap_or_else(|| c[0].to_string())
        })
        .into_owned()
}

pub fn restore(value: &mut Value) {
    walk(value, &restore_text);
}

fn walk(value: &mut Value, f: &dyn Fn(&str) -> String) {
    match value {
        Value::String(t) => *t = f(t),
        Value::Array(items) => items.iter_mut().for_each(|v| walk(v, f)),
        Value::Object(map) => map.values_mut().for_each(|v| walk(v, f)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn hides_people_and_restores_them() {
        let _guard = serial();
        reset();
        set_active(true);
        learn_person(51, "Ravi Kumar", "ravi@corp.com", "ravi.kumar@corp.com");
        learn_person(52, "Me", "m", "");
        learn_customer(9, "Acme Hospital");
        let mut v = json!({
            "name": "Ravi Kumar",
            "email": "ravi.kumar@corp.com",
            "customer": "ACME hospital",
            "note": "Ask ravi kumar or mail stranger@elsewhere.org about Acme Hospital",
            "short": "Me",
            "n": 5,
        });
        scrub(&mut v);
        let text = v.to_string();
        for secret in ["Ravi", "corp.com", "Acme", "stranger", "elsewhere"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        assert!(v["name"].as_str().unwrap().starts_with("user-"));
        assert_eq!(v["short"], "Me");
        assert_eq!(v["n"], 5);
        assert!(v["email"].as_str().unwrap().ends_with("@hidden.invalid"));
        assert_eq!(v["name"], scrub_text("Ravi Kumar"));
        let alias = v["name"].as_str().unwrap().to_string();
        assert_eq!(
            restore_text(&format!("assign to {alias}")),
            "assign to Ravi Kumar"
        );
        let stranger = v["note"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .find(|w| w.ends_with("@hidden.invalid"))
            .unwrap()
            .to_string();
        assert_eq!(restore_text(&stranger), "stranger@elsewhere.org");
        assert_eq!(user_id_by_name("RAVI KUMAR"), Some(51));
    }

    #[test]
    fn aliases_are_stable_and_salted() {
        assert_eq!(digest("salt-one", "user:1"), digest("salt-one", "user:1"));
        assert_ne!(digest("salt-one", "user:1"), digest("salt-two", "user:1"));
        assert_ne!(digest("salt-one", "user:1"), digest("salt-one", "user:2"));
    }

    #[test]
    fn leaves_words_inside_other_words_alone() {
        let _guard = serial();
        reset();
        set_active(true);
        learn_person(1, "Anna", "", "");
        assert_eq!(
            scrub_text("Joanna met Anna"),
            format!("Joanna met {}", scrub_text("Anna"))
        );
        assert!(!scrub_text("Joanna").starts_with("user-"));
    }
}
