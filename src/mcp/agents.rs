use super::Config;
use serde_json::json;

#[derive(Clone, Copy)]
pub enum Agent {
    Claude,
    Codex,
    Cursor,
    OpenCode,
}

impl Agent {
    pub const ALL: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::Cursor, Agent::OpenCode];

    pub fn label(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Cursor => "Cursor",
            Agent::OpenCode => "OpenCode",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Agent::Claude => "agent-claude",
            Agent::Codex => "agent-codex",
            Agent::Cursor => "agent-cursor",
            Agent::OpenCode => "agent-opencode",
        }
    }

    /// What the user should do with the copied text.
    pub fn copied(self) -> &'static str {
        match self {
            Agent::Claude => "Copied the Claude Code command. Paste it into a terminal.",
            Agent::Codex => "Copied the Codex setup. Paste it into a terminal, then restart Codex.",
            Agent::Cursor => {
                "Copied the Cursor install command. Paste it into a terminal and confirm in Cursor."
            }
            Agent::OpenCode => "Copied the OpenCode config. Merge it into your opencode.json.",
        }
    }

    pub fn command(self, cfg: &Config) -> String {
        let (url, auth) = (cfg.url(), format!("Bearer {}", cfg.token));
        match self {
            Agent::Claude => cfg.claude_command(),
            Agent::Codex => format!(
                "grep -qs '^\\[mcp_servers.betterodoo\\]' ~/.codex/config.toml && echo 'betterodoo is already in ~/.codex/config.toml' || {{ mkdir -p ~/.codex; cat >> ~/.codex/config.toml <<'EOF'\n\n[mcp_servers.betterodoo]\nurl = \"{url}\"\nhttp_headers = {{ Authorization = \"{auth}\" }}\nEOF\n}}"
            ),
            Agent::Cursor => {
                let config = json!({"url": url, "headers": {"Authorization": auth}}).to_string();
                let link = format!(
                    "cursor://anysphere.cursor-deeplink/mcp/install?name=betterodoo&config={}",
                    base64(config.as_bytes())
                        .replace('+', "%2B")
                        .replace('/', "%2F")
                        .replace('=', "%3D")
                );
                let open = if cfg!(target_os = "macos") {
                    "open"
                } else if cfg!(windows) {
                    "start \"\""
                } else {
                    "xdg-open"
                };
                format!("{open} \"{link}\"")
            }
            Agent::OpenCode => serde_json::to_string_pretty(&json!({"mcp": {"betterodoo": {
                "type": "remote",
                "url": url,
                "headers": {"Authorization": auth},
                "oauth": false,
                "enabled": true,
            }}}))
            .unwrap_or_default(),
        }
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config {
            enabled: true,
            writes: false,
            host: "127.0.0.1".into(),
            port: 39701,
            token: "a".repeat(64),
            hide_people: false,
            disabled: Vec::new(),
        }
    }

    #[test]
    fn base64_matches_the_standard_vectors() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }

    #[test]
    fn every_agent_gets_the_address_and_token() {
        let c = cfg();
        for agent in Agent::ALL {
            let cmd = agent.command(&c);
            assert!(
                cmd.contains(&c.token) || agent.label() == "Cursor",
                "{}",
                agent.label()
            );
            assert!(!agent.label().is_empty() && agent.icon().starts_with("agent-"));
        }
        assert!(
            Agent::Codex
                .command(&c)
                .contains("http://127.0.0.1:39701/mcp")
        );
        assert!(Agent::OpenCode.command(&c).contains("\"type\": \"remote\""));
    }

    #[test]
    fn cursor_link_carries_the_encoded_config() {
        let cmd = Agent::Cursor.command(&cfg());
        let link = cmd
            .split('"')
            .nth(1)
            .filter(|l| {
                l.starts_with(
                    "cursor://anysphere.cursor-deeplink/mcp/install?name=betterodoo&config=",
                )
            })
            .expect("a deep link");
        let coded = link.split("config=").nth(1).unwrap();
        assert!(!coded.contains(['+', '/', '=']));
    }
}
