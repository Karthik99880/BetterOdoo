pub mod agents;
pub mod drafts;
mod privacy;
pub mod tools;

use crate::{logging, odoo::Odoo, settings, update};
use serde_json::{Value, json};
use std::{
    io::{Cursor, Read},
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, Server};

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 39701;
const GUIDE: &str = include_str!("guide.md");
const GUIDE_URI: &str = "betterodoo://guide";
const MAX_BODY: u64 = 1 << 20;
const MAX_IN_FLIGHT: usize = 16;
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

#[derive(Clone, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub writes: bool,
    pub host: String,
    pub port: u16,
    pub token: String,
    pub hide_people: bool,
    pub disabled: Vec<String>,
}

#[derive(Clone)]
pub enum Status {
    Off,
    Listening(String),
    Failed(String),
}

struct Shared {
    odoo: RwLock<Option<Arc<Odoo>>>,
    config: RwLock<Config>,
    status: Mutex<Status>,
    generation: AtomicU64,
    in_flight: AtomicUsize,
    dirty: AtomicBool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| Shared {
        odoo: RwLock::new(None),
        config: RwLock::new(Config::load()),
        status: Mutex::new(Status::Off),
        generation: AtomicU64::new(0),
        in_flight: AtomicUsize::new(0),
        dirty: AtomicBool::new(false),
    })
}

fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("system random source");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Config {
    fn load() -> Self {
        let flag = |name: &str| settings::read(name).as_deref() == Some("1");
        let mut token = settings::read("mcp-token").unwrap_or_default();
        if token.len() < 32 {
            token = new_token();
            if !cfg!(test) {
                settings::write("mcp-token", &token, true);
            }
        }
        Self {
            enabled: flag("mcp-enabled"),
            writes: flag("mcp-writes"),
            host: settings::read("mcp-host").unwrap_or_else(|| DEFAULT_HOST.into()),
            port: settings::read("mcp-port")
                .and_then(|p| p.parse().ok())
                .unwrap_or(DEFAULT_PORT),
            token,
            hide_people: flag("mcp-hide-people"),
            disabled: settings::read("mcp-disabled-tools")
                .map(|t| t.split(',').map(str::to_string).collect())
                .unwrap_or_default(),
        }
    }

    pub fn tool_enabled(&self, name: &str) -> bool {
        !self.disabled.iter().any(|d| d == name)
    }

    fn save(&self) {
        let flag = |on: bool| if on { "1" } else { "0" };
        settings::write("mcp-enabled", flag(self.enabled), false);
        settings::write("mcp-writes", flag(self.writes), false);
        settings::write("mcp-host", &self.host, false);
        settings::write("mcp-port", &self.port.to_string(), false);
        settings::write("mcp-token", &self.token, true);
        settings::write("mcp-hide-people", flag(self.hide_people), false);
        settings::write("mcp-disabled-tools", &self.disabled.join(","), false);
    }

    pub fn is_loopback(&self) -> bool {
        is_loopback(&self.host)
    }

    fn wildcard(&self) -> bool {
        matches!(self.host.as_str(), "0.0.0.0" | "::" | "[::]")
    }

    /// The URL an agent uses to reach this server.
    pub fn url(&self) -> String {
        let host = if self.wildcard() {
            "localhost"
        } else {
            &self.host
        };
        format!("http://{host}:{}/mcp", self.port)
    }

    /// The one-line command that registers this server with Claude Code.
    pub fn claude_command(&self) -> String {
        format!(
            "claude mcp add --transport http betterodoo {} --header \"Authorization: Bearer {}\"",
            self.url(),
            self.token
        )
    }

    /// The JSON block other MCP clients (`.mcp.json`) accept.
    pub fn json_config(&self) -> String {
        serde_json::to_string_pretty(&json!({"mcpServers": {"betterodoo": {
            "type": "http",
            "url": self.url(),
            "headers": {"Authorization": format!("Bearer {}", self.token)},
        }}}))
        .unwrap_or_default()
    }
}

fn is_loopback(host: &str) -> bool {
    matches!(
        host.trim_matches(['[', ']']).to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

pub fn config() -> Config {
    shared()
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn status() -> Status {
    shared()
        .status
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Gives the server the live Odoo session (or none after sign-out).
pub fn set_odoo(odoo: Option<Arc<Odoo>>) {
    *shared().odoo.write().unwrap_or_else(|e| e.into_inner()) = odoo;
    privacy::reset();
}

/// True once if an agent changed data, so the app can refresh what it shows.
pub fn take_dirty() -> bool {
    shared().dirty.swap(false, SeqCst)
}

/// Applies and saves a settings change, restarting the listener when needed.
pub fn update_config(change: impl FnOnce(&mut Config)) {
    let mut next = config();
    change(&mut next);
    next.save();
    set_config(next);
}

fn set_config(next: Config) {
    let restart = {
        let mut cur = shared().config.write().unwrap_or_else(|e| e.into_inner());
        let restart = (cur.enabled, &cur.host, cur.port, &cur.token)
            != (next.enabled, &next.host, next.port, &next.token);
        *cur = next;
        restart
    };
    if restart {
        start();
    }
}

pub fn regenerate_token() {
    update_config(|c| c.token = new_token());
}

/// Starts (or stops) the listener to match the current settings.
pub fn start() {
    let s = shared();
    let generation = s.generation.fetch_add(1, SeqCst) + 1;
    let cfg = config();
    if !cfg.enabled {
        set_status(generation, Status::Off);
        return;
    }
    logging::add_secret(&cfg.token);
    set_status(generation, Status::Off);
    std::thread::spawn(move || serve(generation, cfg));
}

fn set_status(generation: u64, status: Status) {
    if shared().generation.load(SeqCst) == generation {
        *shared().status.lock().unwrap_or_else(|e| e.into_inner()) = status;
    }
}

fn serve(generation: u64, cfg: Config) {
    let target = (cfg.host.trim_matches(['[', ']']).to_string(), cfg.port);
    let mut bound = None;
    let mut last = String::new();
    // The previous listener may need a moment to release the port.
    for _ in 0..15 {
        match Server::http((target.0.as_str(), target.1)) {
            Ok(s) => {
                bound = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
        if shared().generation.load(SeqCst) != generation {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let Some(server) = bound else {
        log::warn!("MCP server couldn’t start: {last}");
        set_status(
            generation,
            Status::Failed(format!("Couldn’t listen: {last}")),
        );
        return;
    };
    log::info!("MCP server listening on {}:{}", cfg.host, cfg.port);
    set_status(
        generation,
        Status::Listening(format!("{}:{}", cfg.host, cfg.port)),
    );
    while shared().generation.load(SeqCst) == generation {
        match server.recv_timeout(Duration::from_millis(400)) {
            Ok(Some(req)) => {
                if shared().in_flight.fetch_add(1, SeqCst) >= MAX_IN_FLIGHT {
                    shared().in_flight.fetch_sub(1, SeqCst);
                    let _ = req.respond(plain(503, "Too many requests"));
                    continue;
                }
                std::thread::spawn(move || {
                    handle(req);
                    shared().in_flight.fetch_sub(1, SeqCst);
                });
            }
            Ok(None) => {}
            Err(_) => break,
        }
    }
    log::info!("MCP server stopped");
}

type Reply = Response<Cursor<Vec<u8>>>;

fn plain(code: u16, text: &str) -> Reply {
    Response::from_string(text).with_status_code(code)
}

fn json_reply(value: &Value) -> Reply {
    Response::from_string(value.to_string())
        .with_header(Header::from_bytes("Content-Type", "application/json").expect("valid header"))
}

fn header(req: &Request, name: &str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
        .map(|h| h.value.to_string())
}

fn handle(mut req: Request) {
    let cfg = config();
    let reply = respond(&mut req, &cfg);
    let _ = req.respond(reply);
}

fn host_of(authority: &str) -> String {
    let authority = authority.rsplit("://").next().unwrap_or(authority);
    let authority = authority.split('/').next().unwrap_or(authority);
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None => authority.split(':').next().unwrap_or(authority),
    };
    host.to_ascii_lowercase()
}

// Blocks DNS-rebinding and browser requests: only loopback or the configured host may call in.
fn host_allowed(value: &str, cfg: &Config) -> bool {
    let host = host_of(value);
    is_loopback(&host)
        || (!cfg.wildcard() && host == cfg.host.trim_matches(['[', ']']).to_ascii_lowercase())
}

fn token_ok(auth: Option<&str>, token: &str) -> bool {
    let given = auth
        .and_then(|a| {
            a.strip_prefix("Bearer ")
                .or_else(|| a.strip_prefix("bearer "))
        })
        .unwrap_or("");
    let (a, b) = (given.as_bytes(), token.as_bytes());
    // Compares every byte so timing doesn't reveal how much matched.
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn respond(req: &mut Request, cfg: &Config) -> Reply {
    if req.url().split('?').next() != Some("/mcp") {
        return plain(404, "Not found");
    }
    if let Some(host) = header(req, "Host")
        && !host_allowed(&host, cfg)
    {
        return plain(403, "Host not allowed");
    }
    if let Some(origin) = header(req, "Origin")
        && !host_allowed(&origin, cfg)
    {
        return plain(403, "Origin not allowed");
    }
    if !token_ok(header(req, "Authorization").as_deref(), &cfg.token) {
        return plain(401, "Missing or wrong access token")
            .with_header(Header::from_bytes("WWW-Authenticate", "Bearer").expect("valid header"));
    }
    if *req.method() != Method::Post {
        return plain(405, "Use POST")
            .with_header(Header::from_bytes("Allow", "POST").expect("valid header"));
    }
    let mut body = Vec::new();
    if req
        .as_reader()
        .take(MAX_BODY + 1)
        .read_to_end(&mut body)
        .is_err()
        || body.len() as u64 > MAX_BODY
    {
        return plain(413, "Request too large");
    }
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return json_reply(&json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Invalid JSON"}}))
            .with_status_code(400);
    };
    match dispatch(&message, cfg) {
        Some(reply) => json_reply(&reply),
        None => plain(202, ""),
    }
}

// Handles one JSON-RPC message; notifications and client replies get no answer.
fn dispatch(message: &Value, cfg: &Config) -> Option<Value> {
    let id = message.get("id")?.clone();
    let method = message["method"].as_str()?;
    let params = &message["params"];
    let result: Result<Value, (i64, &str)> = match method {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools::list(cfg)})),
        "tools/call" => Ok(tools::call(params, cfg)),
        "resources/list" => Ok(json!({"resources": [{
            "uri": GUIDE_URI,
            "name": "BetterOdoo usage guide",
            "mimeType": "text/markdown",
        }]})),
        "resources/read" if params["uri"] == GUIDE_URI => Ok(json!({"contents": [{
            "uri": GUIDE_URI,
            "mimeType": "text/markdown",
            "text": GUIDE,
        }]})),
        "resources/read" => Err((-32002, "Unknown resource")),
        "prompts/list" => Ok(json!({"prompts": []})),
        _ => Err((-32601, "Method not found")),
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    })
}

fn initialize(params: &Value) -> Value {
    let wanted = params["protocolVersion"].as_str().unwrap_or("");
    let version = PROTOCOLS
        .iter()
        .find(|v| **v == wanted)
        .unwrap_or(&PROTOCOLS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {}, "resources": {}},
        "serverInfo": {"name": "betterodoo", "title": "BetterOdoo", "version": update::VERSION},
        "instructions": GUIDE,
    })
}

fn current_odoo() -> Option<Arc<Odoo>> {
    shared()
        .odoo
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn mark_changed() {
    shared().dirty.store(true, SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(writes: bool) -> Config {
        Config {
            enabled: true,
            writes,
            host: "127.0.0.1".into(),
            port: 0,
            token: "t".repeat(64),
            hide_people: false,
            disabled: Vec::new(),
        }
    }

    fn call(method: &str, params: Value, cfg: &Config) -> Value {
        dispatch(
            &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
            cfg,
        )
        .unwrap()
    }

    #[test]
    fn initialize_negotiates_version_and_carries_the_guide() {
        let r = call(
            "initialize",
            json!({"protocolVersion": "2025-03-26"}),
            &cfg(false),
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "betterodoo");
        assert!(
            r["result"]["instructions"]
                .as_str()
                .unwrap()
                .contains("sub-task")
        );
        let r = call(
            "initialize",
            json!({"protocolVersion": "1999-01-01"}),
            &cfg(false),
        );
        assert_eq!(r["result"]["protocolVersion"], PROTOCOLS[0]);
    }

    #[test]
    fn notifications_get_no_reply() {
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(dispatch(&note, &cfg(false)).is_none());
    }

    #[test]
    fn unknown_methods_are_errors() {
        let r = call("nope", json!({}), &cfg(false));
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn guide_is_served_as_a_resource() {
        let r = call("resources/read", json!({"uri": GUIDE_URI}), &cfg(false));
        assert!(
            r["result"]["contents"][0]["text"]
                .as_str()
                .unwrap()
                .contains("whoami")
        );
    }

    #[test]
    fn token_must_match_exactly() {
        let token = "a".repeat(64);
        assert!(token_ok(Some(&format!("Bearer {token}")), &token));
        assert!(!token_ok(Some(&format!("Bearer {}b", &token[1..])), &token));
        assert!(!token_ok(Some("Bearer short"), &token));
        assert!(!token_ok(Some(&token), &token));
        assert!(!token_ok(None, &token));
    }

    #[test]
    fn only_loopback_or_the_configured_host_may_call() {
        let c = cfg(false);
        assert!(host_allowed("localhost:39701", &c));
        assert!(host_allowed("127.0.0.1:39701", &c));
        assert!(host_allowed("[::1]:39701", &c));
        assert!(host_allowed("http://localhost:3000", &c));
        assert!(!host_allowed("evil.example.com", &c));
        let lan = Config {
            host: "mcp.example.com".into(),
            ..c
        };
        assert!(host_allowed("MCP.example.com:80", &lan));
        assert!(!host_allowed("evil.example.com", &lan));
    }

    #[test]
    fn serves_mcp_over_http_and_enforces_the_token() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let c = Config { port, ..cfg(false) };
        set_config(c.clone());
        start();
        for _ in 0..50 {
            if matches!(status(), Status::Listening(_)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            matches!(status(), Status::Listening(_)),
            "server did not start"
        );

        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let url = format!("http://127.0.0.1:{port}/mcp");
        let auth = format!("Bearer {}", c.token);
        let post = |token: Option<&str>, body: Value| {
            let mut req = agent.post(&url);
            if let Some(t) = token {
                req = req.header("Authorization", t);
            }
            req.send_json(body).unwrap()
        };

        assert_eq!(post(None, json!({})).status(), 401);
        assert_eq!(post(Some("Bearer nope"), json!({})).status(), 401);
        let get = agent
            .get(&url)
            .header("Authorization", &auth)
            .call()
            .unwrap();
        assert_eq!(get.status(), 405);

        let mut init = post(
            Some(&auth),
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
        );
        assert_eq!(init.status(), 200);
        let init: Value = init.body_mut().read_json().unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "betterodoo");

        let note = post(
            Some(&auth),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        assert_eq!(note.status(), 202);

        let mut list = post(
            Some(&auth),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        let list: Value = list.body_mut().read_json().unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 13);

        let mut denied = post(
            Some(&auth),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "create_task", "arguments": {"name": "x"}}}),
        );
        let denied: Value = denied.body_mut().read_json().unwrap();
        assert_eq!(denied["result"]["isError"], true);

        set_config(Config {
            enabled: false,
            ..c
        });
        assert!(matches!(status(), Status::Off));
    }

    #[test]
    fn setup_snippets_use_the_url_and_token() {
        let c = cfg(false);
        assert!(c.claude_command().contains("http://127.0.0.1:0/mcp"));
        assert!(c.claude_command().contains(&c.token));
        assert!(c.json_config().contains("\"type\": \"http\""));
        let any = Config {
            host: "0.0.0.0".into(),
            ..c
        };
        assert!(any.url().starts_with("http://localhost:"));
    }
}
