<p align="center">
  <img src="assets/logo/icon-512.png" alt="BetterOdoo" width="96">
</p>

# BetterOdoo

A fast, native desktop client for Odoo Project. It is written in Rust with
[GPUI](https://www.gpui.rs) and talks to your Odoo database over its JSON-RPC
API, so there is no browser tab, no scraping and nothing to install on the
server.

It works on macOS, Windows and Linux.

## What it does

- Task list with sub-tasks, filters by person, status and project, and a
  plain-language filter box.
- Task pages with description, comments, sub-tasks and time entries.
- Personal To-Dos, Timesheets and an Employees directory.
- Quick task creation with project, due date, priority and assignees.
- A local MCP server that lets coding agents (Claude Code, Codex, Cursor,
  OpenCode) read your tasks and, if you allow it, change them.

## Install

Download the installer for your system from the
[Releases](https://github.com/SELECT-stupidity-FROM-discord/BetterOdoo/releases)
page:

| System  | File                                  |
| ------- | ------------------------------------- |
| macOS   | `.dmg` (Apple silicon and Intel)      |
| Windows | `.msi`                                |
| Linux   | `.AppImage` or `.tar.gz`              |

The macOS build is ad-hoc signed, not notarized. If macOS refuses to open it,
right-click the app and choose Open the first time.

## Signing in

Enter your Odoo address (for example `yourco.odoo.com`), then pick a method:

- **Browser window**: sign in on Odoo's own page. Works with SSO, 2FA and
  passwords, and connects automatically.
- **Email and password**: only if you have no 2FA.
- **API key**: create one in your Odoo profile under Account Security. Works
  with any sign-in method, including Google and Microsoft.

Credentials are kept in the system keychain. The app acts as you, with exactly
your Odoo permissions.

## Plain-language filter

The filter box on the task list can turn a sentence into filters using a local
model through [Ollama](https://ollama.com). Nothing is sent to a hosted
service. By default it expects Ollama at `http://localhost:11434/v1`; set
`AI_BASE_URL` to use another OpenAI-compatible endpoint.

## Agents (MCP)

Open Settings and find the Agents section. Turn on "Let coding agents connect"
and the app starts an MCP server on `127.0.0.1`, protected by a bearer token.
Pick your agent under "Agent command" to copy its setup. For Antigravity,
merge the copied JSON into its shared `mcp_config.json` (used by both the App
and IDE), then reload MCP servers. The config is under your home directory:
`~/.gemini/config/mcp_config.json` on macOS/Linux or
`%USERPROFILE%\.gemini\config\mcp_config.json` on Windows.

- **Reads only by default.** "Allow agents to make changes" is off until you
  turn it on.
- **Tool allow list.** Under Agents: advanced you can switch individual tools
  off. Turned-off tools are hidden from agents and refused if called.
- **Privacy mode.** Replaces colleague and customer names, logins and emails
  with stable ids such as `user-3fa91c2b`, so an agent can still refer to the
  same person without seeing who they are.
- **Draft inbox.** Agents can propose sub-tasks. They show up on the parent
  task for you to edit, accept or discard; nothing is created until you accept.

The server is local only unless you enter another address. If you do, put it
behind HTTPS: the connection itself is not encrypted.

Available tools: `whoami`, `find`, `list_stages`, `search_tasks`, `get_task`,
`list_timesheets`, `propose_subtasks`, `create_task`, `add_subtasks`,
`update_task`, `set_task_done`, `log_time` and `add_comment`. There is no
delete tool.

## Build from source

You need a recent stable Rust toolchain.

```sh
git clone https://github.com/SELECT-stupidity-FROM-discord/BetterOdoo
cd BetterOdoo
cargo run --release
```

On Linux, install the development packages GPUI needs first (the exact list is
in `.github/workflows/build.yml`). Run the tests with `cargo test`.

Packaging scripts for the `.dmg` and `.msi` are in `packaging/`. Pushing a tag
that starts with `v` builds and publishes all installers through GitHub
Actions.

## Logs

Session and crash logs are written locally with names, emails and server
addresses removed. They are never uploaded. On macOS they live in
`~/Library/Logs`.

## Status

Early software. Reading tasks, timesheets and the MCP server are the most
tested parts. Windows and Linux builds are produced by CI but have had less
real-world use than macOS.

## License

BetterOdoo is licensed under the [Mozilla Public License 2.0](LICENSE). In
short: you can use, modify and distribute it, including in commercial work, but
changes to MPL-covered files must stay under the MPL when you distribute them.
