use super::{Config, current_odoo, drafts, mark_changed, privacy};
use crate::{
    date,
    odoo::{NewTaskInput, Odoo, Task, Timesheet, WorkItem, paragraphs},
};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

struct Tool {
    name: &'static str,
    write: bool,
    about: &'static str,
    schema: Value,
}

fn schema(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

fn defs() -> Vec<Tool> {
    let id = |what: &str| json!({"type": "integer", "description": what});
    let text = |what: &str| json!({"type": "string", "description": what});
    let ids =
        |what: &str| json!({"type": "array", "items": {"type": "integer"}, "description": what});
    let tool = |name, write, about, schema| Tool {
        name,
        write,
        about,
        schema,
    };
    vec![
        tool(
            "whoami",
            false,
            "Who the user is: their Odoo user id, name, login, email, company and Odoo version. Call this first; use `user_id` for assignee filters.",
            schema(json!({}), &[]),
        ),
        tool(
            "find",
            false,
            "Look up the id of a project, user, customer or tag by name (up to 25 matches). Use it to turn names into ids for the other tools.",
            schema(
                json!({
                    "kind": {"type": "string", "enum": ["project", "user", "customer", "tag"]},
                    "query": text("Part of the name; empty lists the first matches"),
                }),
                &["kind"],
            ),
        ),
        tool(
            "list_stages",
            false,
            "The stages (columns such as To Do, In Progress) of a project, in order. Stage ids are per project.",
            schema(
                json!({"project_id": id("Project id from `find`")}),
                &["project_id"],
            ),
        ),
        tool(
            "search_tasks",
            false,
            "Search tasks and sub-tasks. Returns a flat list; each task has `parent_id` (null at the top level). Defaults to open tasks, 25 results.",
            schema(
                json!({
                    "query": text("Text in the task name"),
                    "project_id": id("Only this project"),
                    "assignee": {"type": ["string", "integer"], "description": "\"me\" or a user id"},
                    "stage_id": id("Only this stage"),
                    "status": {"type": "string", "enum": ["open", "done", "all"], "description": "Default open"},
                    "parent_id": id("Only the direct sub-tasks of this task"),
                    "top_level_only": {"type": "boolean", "description": "Only tasks that are not sub-tasks"},
                    "limit": id("1 to 100, default 25"),
                }),
                &[],
            ),
        ),
        tool(
            "get_task",
            false,
            "One task in full: details, plain-text description, its direct sub-tasks and its timesheet entries.",
            schema(json!({"id": id("Task id")}), &["id"]),
        ),
        tool(
            "list_timesheets",
            false,
            "Timesheet entries (hours logged), newest first, with a total. Your own by default.",
            schema(
                json!({
                    "task_id": id("Only this task"),
                    "date_from": text("YYYY-MM-DD, inclusive"),
                    "date_to": text("YYYY-MM-DD, inclusive"),
                    "everyone": {"type": "boolean", "description": "Include other people's entries you can see"},
                    "limit": id("1 to 200, default 50"),
                }),
                &[],
            ),
        ),
        tool(
            "create_task",
            true,
            "Create a task. With `parent_id` it becomes a sub-task of that task (and uses its project). With neither project nor parent it is a private To-Do. Assigned to the user unless `assignee_ids` is given. Needs \"Allow agents to make changes\".",
            schema(
                json!({
                    "name": text("Task title"),
                    "project_id": id("Project id"),
                    "parent_id": id("Make this a sub-task of this task id"),
                    "description": text("Plain text"),
                    "stage_id": id("Stage id from `list_stages`"),
                    "deadline": text("YYYY-MM-DD"),
                    "high_priority": {"type": "boolean"},
                    "assignee_ids": ids("User ids; replaces the default of the current user"),
                    "tag_ids": ids("Tag ids"),
                    "customer_id": id("Customer (partner) id"),
                }),
                &["name"],
            ),
        ),
        tool(
            "update_task",
            true,
            "Change fields of a task; only the fields you pass change. Use `parent_id` to move it under another task (0 = back to the top level), `deadline: \"\"` to clear the deadline. Needs \"Allow agents to make changes\".",
            schema(
                json!({
                    "id": id("Task id"),
                    "name": text("New title"),
                    "description": text("Replaces the description; plain text"),
                    "stage_id": id("Stage id"),
                    "project_id": id("Move to this project"),
                    "parent_id": id("New parent task id, or 0 for none"),
                    "deadline": text("YYYY-MM-DD, or empty to clear"),
                    "high_priority": {"type": "boolean"},
                    "assignee_ids": ids("User ids; replaces all assignees"),
                    "tag_ids": ids("Tag ids; replaces all tags"),
                    "customer_id": id("Customer (partner) id"),
                }),
                &["id"],
            ),
        ),
        tool(
            "set_task_done",
            true,
            "Mark a task done, or reopen it with `done: false`. Does not affect its sub-tasks or its stage. Needs \"Allow agents to make changes\".",
            schema(
                json!({"id": id("Task id"), "done": {"type": "boolean", "description": "Default true"}}),
                &["id"],
            ),
        ),
        tool(
            "propose_subtasks",
            false,
            "Suggest sub-tasks for the user to review. They appear in BetterOdoo on the parent task, where the user can edit, accept or discard them; nothing is created in Odoo until they accept. Works even when changes are turned off. Prefer this over `add_subtasks` unless the user clearly asked you to create them directly.",
            schema(
                json!({
                    "parent_id": id("Parent task id; it must have a project"),
                    "subtasks": {"type": "array", "minItems": 1, "maxItems": 50, "items": {
                        "type": "object",
                        "properties": {
                            "name": text("Sub-task title"),
                            "hours": {"type": "number", "description": "Decimal hours worked, 0 for none"},
                            "date": text("YYYY-MM-DD the work was done; default today"),
                            "done": {"type": "boolean", "description": "Suggest it as already done; default false"},
                            "assignee_ids": ids("Suggested Odoo user ids; empty means the current user"),
                        },
                        "required": ["name"],
                    }},
                    "note": text("One line on why these sub-tasks, shown to the user"),
                }),
                &["parent_id", "subtasks"],
            ),
        ),
        tool(
            "add_subtasks",
            true,
            "Create several sub-tasks under a task at once. A sub-task with `hours` also logs that time, on the PARENT task, described by the sub-task's name; don't log the same time again with `log_time`. Needs \"Allow agents to make changes\".",
            schema(
                json!({
                    "parent_id": id("Parent task id"),
                    "subtasks": {"type": "array", "minItems": 1, "maxItems": 50, "items": {
                        "type": "object",
                        "properties": {
                            "name": text("Sub-task title"),
                            "hours": {"type": "number", "description": "Decimal hours worked, 0 to skip logging time"},
                            "date": text("YYYY-MM-DD the work was done; default today"),
                            "done": {"type": "boolean", "description": "Mark it done; default false"},
                            "assignee_ids": ids("Odoo user ids; empty means the current user"),
                        },
                        "required": ["name"],
                    }},
                }),
                &["parent_id", "subtasks"],
            ),
        ),
        tool(
            "log_time",
            true,
            "Add one timesheet entry to a task. Hours are decimal (1.5 = 1h30), above 0 and at most 24. Needs \"Allow agents to make changes\".",
            schema(
                json!({
                    "task_id": id("Task id; the task must have a project"),
                    "hours": {"type": "number"},
                    "description": text("What was done"),
                    "date": text("YYYY-MM-DD; default today"),
                }),
                &["task_id", "hours", "description"],
            ),
        ),
        tool(
            "add_comment",
            true,
            "Post a message on a task. Internal notes are seen only by colleagues, not followers outside the company. Needs \"Allow agents to make changes\".",
            schema(
                json!({
                    "task_id": id("Task id"),
                    "text": text("Plain text"),
                    "internal": {"type": "boolean", "description": "Internal note (default true) or a message to followers"},
                }),
                &["task_id", "text"],
            ),
        ),
    ]
}

/// The tool list for `tools/list`.
pub fn list(cfg: &Config) -> Vec<Value> {
    defs()
        .into_iter()
        .filter(|t| cfg.tool_enabled(t.name))
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.about,
                "inputSchema": t.schema,
                "annotations": {"readOnlyHint": !t.write, "destructiveHint": false, "openWorldHint": false},
            })
        })
        .collect()
}

pub struct ToolInfo {
    pub name: &'static str,
    pub write: bool,
    pub summary: String,
}

/// Every tool with a one-sentence summary, for the settings screen.
pub fn catalogue() -> Vec<ToolInfo> {
    defs()
        .into_iter()
        .map(|t| ToolInfo {
            name: t.name,
            write: t.write,
            summary: t.about.split(". ").next().unwrap_or(t.about).trim_end_matches('.').to_string(),
        })
        .collect()
}

fn prime(odoo: &Odoo) -> Result<()> {
    if !privacy::needs_prime() {
        return Ok(());
    }
    let rows = odoo.call(
        "res.users",
        "search_read",
        json!({"domain": [["share", "=", false]], "fields": ["name", "login", "email"], "limit": 1000}),
    )?;
    for r in rows.as_array().into_iter().flatten() {
        let text = |k: &str| r[k].as_str().unwrap_or("").to_string();
        privacy::learn_person(r["id"].as_i64().unwrap_or(0), &text("name"), &text("login"), &text("email"));
    }
    privacy::mark_primed();
    Ok(())
}

fn fail(message: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": message.into()}], "isError": true})
}

/// Runs one `tools/call`, returning an MCP tool result (errors are results, not protocol errors).
pub fn call(params: &Value, cfg: &Config) -> Value {
    let name = params["name"].as_str().unwrap_or("");
    let none = json!({});
    let args = if params["arguments"].is_object() {
        &params["arguments"]
    } else {
        &none
    };
    let Some(tool) = defs().into_iter().find(|t| t.name == name) else {
        return fail(format!("Unknown tool `{name}`."));
    };
    if !cfg.tool_enabled(name) {
        log::info!("mcp {name}: refused, tool is turned off");
        return fail(
            "The user turned this tool off in BetterOdoo → Settings → Agents → Advanced. Don’t retry; tell them if you need it.",
        );
    }
    if tool.write && !cfg.writes {
        log::info!("mcp {name}: refused, changes are off");
        return fail(
            "Changes are turned off. Ask the user to enable “Allow agents to make changes” in BetterOdoo → Settings → Agents, then try again.",
        );
    }
    let Some(odoo) = current_odoo() else {
        return fail(
            "BetterOdoo isn’t signed in to Odoo. Ask the user to open the app and sign in.",
        );
    };
    let hide = cfg.hide_people;
    privacy::set_active(hide);
    let mut args = args.clone();
    if hide {
        // Fail closed: without the people list, names could slip through unhidden.
        if let Err(e) = prime(&odoo) {
            log::warn!("mcp {name}: privacy mode couldn’t load people: {e}");
            return fail("Privacy mode couldn’t load the people list from Odoo. Try again in a moment.");
        }
        privacy::restore(&mut args);
    }
    match run(name, &odoo, &args) {
        Ok(mut result) => {
            log::info!("mcp {name}: ok");
            if tool.write {
                mark_changed();
            }
            if hide {
                privacy::scrub(&mut result);
            }
            json!({"content": [{"type": "text", "text": result.to_string()}]})
        }
        Err(e) => {
            log::warn!("mcp {name}: failed: {e}");
            let message = e.to_string();
            fail(if hide { privacy::scrub_text(&message) } else { message })
        }
    }
}

fn run(name: &str, odoo: &Odoo, a: &Value) -> Result<Value> {
    match name {
        "whoami" => odoo.whoami(),
        "find" => find(odoo, a),
        "list_stages" => {
            let stages = odoo.stages(req_int(a, "project_id")?)?;
            Ok(json!(
                stages
                    .iter()
                    .map(|s| json!({"id": s.id, "name": s.name, "folded": s.fold}))
                    .collect::<Vec<_>>()
            ))
        }
        "search_tasks" => {
            let limit = arg_int(a, "limit").unwrap_or(25).clamp(1, 100) as usize;
            let tasks = odoo.search_tasks(task_domain(a, odoo.uid())?, limit)?;
            Ok(
                json!({"count": tasks.len(), "limit_reached": tasks.len() == limit, "tasks": tasks.iter().map(task_json).collect::<Vec<_>>()}),
            )
        }
        "get_task" => get_task(odoo, req_int(a, "id")?),
        "list_timesheets" => list_timesheets(odoo, a),
        "create_task" => create_task(odoo, a),
        "update_task" => update_task(odoo, a),
        "set_task_done" => {
            let id = req_int(a, "id")?;
            odoo.set_done(id, arg_bool(a, "done").unwrap_or(true))?;
            Ok(task_json(&odoo.task_by_id(id)?))
        }
        "add_subtasks" => add_subtasks(odoo, a),
        "propose_subtasks" => propose_subtasks(odoo, a),
        "log_time" => log_time(odoo, a),
        "add_comment" => {
            let id = req_int(a, "task_id")?;
            odoo.post_message(
                id,
                req_str(a, "text")?,
                arg_bool(a, "internal").unwrap_or(true),
            )?;
            Ok(json!({"posted_on": id}))
        }
        _ => bail!("Unknown tool `{name}`."),
    }
}

fn find(odoo: &Odoo, a: &Value) -> Result<Value> {
    let model = match req_str(a, "kind")? {
        "project" => "project.project",
        "user" => "res.users",
        "customer" => "res.partner",
        "tag" => "project.tags",
        other => bail!("`kind` must be project, user, customer or tag, not `{other}`."),
    };
    let rows = odoo.options(model, arg_str(a, "query").unwrap_or(""))?;
    for (id, name) in &rows {
        match model {
            "res.users" => privacy::learn_person(*id, name, "", ""),
            "res.partner" => privacy::learn_customer(*id, name),
            _ => {}
        }
    }
    Ok(json!(
        rows.iter()
            .map(|(id, name)| json!({"id": id, "name": name}))
            .collect::<Vec<_>>()
    ))
}

fn task_domain(a: &Value, uid: i64) -> Result<Value> {
    let mut d = Vec::new();
    if let Some(q) = arg_str(a, "query") {
        d.push(json!(["name", "ilike", q]));
    }
    if let Some(p) = arg_int(a, "project_id") {
        d.push(json!(["project_id", "=", p]));
    }
    match a.get("assignee") {
        Some(v) if v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("me")) => {
            d.push(json!(["user_ids", "in", [uid]]))
        }
        Some(v) if !v.is_null() => match int(v).or_else(|| v.as_str().and_then(privacy::user_id_by_name)) {
            Some(id) => d.push(json!(["user_ids", "in", [id]])),
            None => bail!("`assignee` must be \"me\" or a user id."),
        },
        _ => {}
    }
    if let Some(s) = arg_int(a, "stage_id") {
        d.push(json!(["stage_id", "=", s]));
    }
    match arg_str(a, "status").unwrap_or("open") {
        "open" => d.push(json!(["state", "not in", ["1_done", "1_canceled"]])),
        "done" => d.push(json!(["state", "=", "1_done"])),
        "all" => {}
        other => bail!("`status` must be open, done or all, not `{other}`."),
    }
    if let Some(p) = arg_int(a, "parent_id") {
        d.push(json!(["parent_id", "=", p]));
    } else if arg_bool(a, "top_level_only") == Some(true) {
        d.push(json!(["parent_id", "=", false]));
    }
    Ok(json!(d))
}

fn task_json(t: &Task) -> Value {
    if let Some((id, name)) = &t.partner {
        privacy::learn_customer(*id, name);
    }
    json!({
        "id": t.id,
        "name": t.name,
        "project": t.project,
        "project_id": t.project_id,
        "parent_id": t.parent.as_ref().map(|p| p.0),
        "parent": t.parent.as_ref().map(|p| &p.1),
        "stage": t.stage,
        "state": t.state,
        "done": t.done,
        "assignees": t.assignees,
        "deadline": t.deadline,
        "high_priority": t.priority_high,
        "hours_logged": t.logged_hours,
        "tags": t.tags.iter().map(|(_, n)| n).collect::<Vec<_>>(),
        "customer": t.partner.as_ref().map(|p| &p.1),
        "customer_id": t.partner.as_ref().map(|p| p.0),
    })
}

fn timesheet_json(t: &Timesheet) -> Value {
    json!({
        "id": t.id,
        "date": t.date,
        "hours": t.hours,
        "description": t.name,
        "user": t.user,
        "task_id": t.task.as_ref().map(|x| x.0),
        "task": t.task.as_ref().map(|x| &x.1),
        "project": t.project,
    })
}

fn get_task(odoo: &Odoo, id: i64) -> Result<Value> {
    let mut v = task_json(&odoo.task_by_id(id)?);
    let description = plain_text(&odoo.description(id)?);
    v["description"] = json!(description.chars().take(4000).collect::<String>());
    let kids = odoo.search_tasks(json!([["parent_id", "=", id]]), 100)?;
    v["subtasks"] = json!(kids.iter().map(task_json).collect::<Vec<_>>());
    let sheets = odoo.timesheets(id)?;
    v["timesheets"] = json!(
        sheets
            .iter()
            .take(50)
            .map(timesheet_json)
            .collect::<Vec<_>>()
    );
    Ok(v)
}

fn list_timesheets(odoo: &Odoo, a: &Value) -> Result<Value> {
    let mut d = vec![json!(["project_id", "!=", false])];
    if let Some(t) = arg_int(a, "task_id") {
        d.push(json!(["task_id", "=", t]));
    }
    if let Some(from) = arg_date(a, "date_from")? {
        d.push(json!(["date", ">=", from]));
    }
    if let Some(to) = arg_date(a, "date_to")? {
        d.push(json!(["date", "<=", to]));
    }
    if arg_bool(a, "everyone") != Some(true) {
        d.push(json!(["user_id", "=", odoo.uid()]));
    }
    let limit = arg_int(a, "limit").unwrap_or(50).clamp(1, 200) as usize;
    let rows = odoo.timesheets_where(json!(d), limit)?;
    let total: f64 = rows.iter().map(|r| r.hours).sum();
    Ok(
        json!({"count": rows.len(), "total_hours": total, "entries": rows.iter().map(timesheet_json).collect::<Vec<_>>()}),
    )
}

fn create_task(odoo: &Odoo, a: &Value) -> Result<Value> {
    let parent = arg_int(a, "parent_id").filter(|p| *p > 0);
    let mut project = arg_int(a, "project_id");
    if let Some(p) = parent
        && project.is_none()
    {
        project = Some(
            odoo.task_by_id(p)?
                .project_id
                .ok_or_else(|| anyhow!("The parent task has no project, so it can’t have sub-tasks. Pass a `project_id` too."))?,
        );
    }
    let id = odoo.create_task(&NewTaskInput {
        name: req_str(a, "name")?.to_string(),
        description: arg_str(a, "description").map(String::from),
        project_id: project,
        stage_id: arg_int(a, "stage_id"),
        deadline: arg_date(a, "deadline")?,
        priority_high: arg_bool(a, "high_priority").unwrap_or(false),
        user_ids: arg_ids(a, "assignee_ids").unwrap_or_default(),
        tag_ids: arg_ids(a, "tag_ids").unwrap_or_default(),
        partner_id: arg_int(a, "customer_id"),
        parent_id: parent,
    })?;
    Ok(odoo
        .task_by_id(id)
        .map_or_else(|_| json!({"id": id}), |t| task_json(&t)))
}

fn update_task(odoo: &Odoo, a: &Value) -> Result<Value> {
    let id = req_int(a, "id")?;
    let mut vals = serde_json::Map::new();
    if let Some(n) = arg_str(a, "name") {
        vals.insert("name".into(), json!(n));
    }
    if let Some(d) = a.get("description").and_then(Value::as_str) {
        vals.insert(
            "description".into(),
            json!(if d.trim().is_empty() {
                String::new()
            } else {
                paragraphs(d.trim())
            }),
        );
    }
    if let Some(s) = arg_int(a, "stage_id") {
        vals.insert("stage_id".into(), json!(s));
    }
    if let Some(p) = arg_int(a, "project_id") {
        vals.insert("project_id".into(), json!(p));
    }
    if let Some(v) = a.get("parent_id") {
        let parent = if v.is_null() {
            0
        } else {
            int(v).ok_or_else(|| anyhow!("`parent_id` must be a task id, or 0."))?
        };
        vals.insert(
            "parent_id".into(),
            if parent > 0 {
                json!(parent)
            } else {
                json!(false)
            },
        );
    }
    if let Some(v) = a.get("deadline") {
        let cleared = v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty());
        vals.insert(
            "date_deadline".into(),
            if cleared {
                json!(false)
            } else {
                json!(arg_date(a, "deadline")?)
            },
        );
    }
    if let Some(high) = arg_bool(a, "high_priority") {
        vals.insert("priority".into(), json!(if high { "1" } else { "0" }));
    }
    if let Some(ids) = arg_ids(a, "assignee_ids") {
        vals.insert("user_ids".into(), json!([[6, 0, ids]]));
    }
    if let Some(ids) = arg_ids(a, "tag_ids") {
        vals.insert("tag_ids".into(), json!([[6, 0, ids]]));
    }
    if let Some(c) = arg_int(a, "customer_id") {
        vals.insert("partner_id".into(), json!(c));
    }
    if vals.is_empty() {
        bail!("Nothing to update: pass at least one field besides `id`.");
    }
    odoo.set_fields(id, Value::Object(vals))?;
    Ok(task_json(&odoo.task_by_id(id)?))
}

fn add_subtasks(odoo: &Odoo, a: &Value) -> Result<Value> {
    let parent = odoo.task_by_id(req_int(a, "parent_id")?)?;
    if parent.project_id.is_none() {
        bail!("The parent task has no project, so it can’t have sub-tasks.");
    }
    let items = work_items(a)?;
    let warning = odoo.add_work(&parent, &items)?;
    let kids = odoo.search_tasks(json!([["parent_id", "=", parent.id]]), 100)?;
    Ok(json!({
        "created": items.len(),
        "parent_id": parent.id,
        "warning": warning,
        "subtasks_now": kids.iter().map(|k| json!({"id": k.id, "name": k.name, "done": k.done})).collect::<Vec<_>>(),
    }))
}

fn work_items(a: &Value) -> Result<Vec<WorkItem>> {
    let rows = a["subtasks"]
        .as_array()
        .filter(|r| !r.is_empty())
        .ok_or_else(|| anyhow!("`subtasks` must be a non-empty list."))?;
    if rows.len() > 50 {
        bail!("At most 50 sub-tasks per call.");
    }
    let today = date::iso(date::today());
    rows.iter()
        .map(|r| {
            let hours = r["hours"].as_f64().unwrap_or(0.);
            if !(0. ..=24.).contains(&hours) {
                bail!("`hours` must be between 0 and 24.");
            }
            Ok(WorkItem {
                name: req_str(r, "name")?.to_string(),
                hours,
                date: arg_date(r, "date")?.unwrap_or_else(|| today.clone()),
                done: arg_bool(r, "done").unwrap_or(false),
                user_ids: work_item_assignees(r)?,
            })
        })
        .collect()
}

fn work_item_assignees(item: &Value) -> Result<Vec<i64>> {
    let Some(value) = item.get("assignee_ids") else {
        return Ok(Vec::new());
    };
    let ids = value
        .as_array()
        .ok_or_else(|| anyhow!("`assignee_ids` must be a list of positive user ids."))?;
    ids.iter()
        .map(|value| {
            let id = int(value)
                .filter(|id| *id > 0)
                .ok_or_else(|| anyhow!("`assignee_ids` must contain positive user ids."))?;
            Ok(id)
        })
        .collect()
}

fn propose_subtasks(odoo: &Odoo, a: &Value) -> Result<Value> {
    let parent = odoo.task_by_id(req_int(a, "parent_id")?)?;
    if parent.project_id.is_none() {
        bail!("The parent task has no project, so it can’t have sub-tasks.");
    }
    let items = work_items(a)?;
    let queued = items.len();
    let id = drafts::add(
        parent.id,
        &parent.name,
        arg_str(a, "note").unwrap_or(""),
        items,
    )?;
    Ok(json!({
        "proposal_id": id,
        "queued": queued,
        "parent_id": parent.id,
        "message": "Saved for the user to review in BetterOdoo. Nothing has been created in Odoo yet.",
    }))
}

fn log_time(odoo: &Odoo, a: &Value) -> Result<Value> {
    let task = odoo.task_by_id(req_int(a, "task_id")?)?;
    if task.project_id.is_none() {
        bail!("This task has no project, so time can’t be logged on it.");
    }
    let hours = a
        .get("hours")
        .and_then(|h| h.as_f64().or_else(|| h.as_str()?.trim().parse().ok()))
        .ok_or_else(|| anyhow!("`hours` is required (a number)."))?;
    if !(hours > 0. && hours <= 24.) {
        bail!("`hours` must be above 0 and at most 24.");
    }
    let day = arg_date(a, "date")?.unwrap_or_else(|| date::iso(date::today()));
    odoo.add_timesheet(
        &task,
        &WorkItem {
            name: req_str(a, "description")?.to_string(),
            hours,
            date: day.clone(),
            done: false,
            user_ids: Vec::new(),
        },
    )?;
    Ok(json!({"task_id": task.id, "hours": hours, "date": day}))
}

fn int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

fn arg_int(a: &Value, key: &str) -> Option<i64> {
    a.get(key).and_then(int)
}

fn req_int(a: &Value, key: &str) -> Result<i64> {
    arg_int(a, key).ok_or_else(|| anyhow!("`{key}` is required (a number)."))
}

fn arg_str<'a>(a: &'a Value, key: &str) -> Option<&'a str> {
    a.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn req_str<'a>(a: &'a Value, key: &str) -> Result<&'a str> {
    arg_str(a, key).ok_or_else(|| anyhow!("`{key}` is required."))
}

fn arg_bool(a: &Value, key: &str) -> Option<bool> {
    let v = a.get(key)?;
    v.as_bool().or_else(|| match v.as_str()? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    })
}

fn arg_ids(a: &Value, key: &str) -> Option<Vec<i64>> {
    Some(a.get(key)?.as_array()?.iter().filter_map(int).collect())
}

fn arg_date(a: &Value, key: &str) -> Result<Option<String>> {
    match arg_str(a, key) {
        Some(s) if date::is_valid(s) => Ok(Some(s.to_string())),
        Some(_) => bail!("`{key}` must be a date like 2026-03-31."),
        None => Ok(None),
    }
}

// Turns Odoo's HTML description into readable text.
fn plain_text(html: &str) -> String {
    let (mut out, mut tag, mut in_tag) = (String::new(), String::new(), false);
    for c in html.chars() {
        match c {
            '<' => (in_tag, tag) = (true, String::new()),
            '>' if in_tag => {
                in_tag = false;
                let name = tag
                    .trim_start_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let closing = tag.starts_with('/');
                // Line breaks come from <br> and from the end of a block, never its start.
                if name == "br"
                    || (closing
                        && matches!(
                            name.as_str(),
                            "p" | "div" | "li" | "h1" | "h2" | "h3" | "tr"
                        ))
                {
                    out.push('\n');
                }
            }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    let text = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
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
            token: "x".repeat(64),
            hide_people: false,
            disabled: Vec::new(),
        }
    }

    #[test]
    fn exposes_every_capability_with_correct_write_flags() {
        let tools = list(&cfg(false));
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        for expected in [
            "whoami",
            "find",
            "list_stages",
            "search_tasks",
            "get_task",
            "list_timesheets",
            "create_task",
            "update_task",
            "set_task_done",
            "add_subtasks",
            "propose_subtasks",
            "log_time",
            "add_comment",
        ] {
            assert!(names.contains(&expected), "missing {expected}");
        }
        let read_only = |n: &str| {
            tools.iter().find(|t| t["name"] == n).unwrap()["annotations"]["readOnlyHint"] == true
        };
        assert!(read_only("whoami") && read_only("search_tasks") && read_only("list_timesheets"));
        assert!(read_only("propose_subtasks"));
        assert!(!read_only("create_task") && !read_only("log_time") && !read_only("set_task_done"));
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
    }

    #[test]
    fn turned_off_tools_are_hidden_and_refused() {
        let off = Config {
            disabled: vec!["log_time".into(), "whoami".into()],
            ..cfg(true)
        };
        let names: Vec<String> = list(&off).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert!(!names.contains(&"log_time".to_string()) && !names.contains(&"whoami".to_string()));
        assert!(names.contains(&"create_task".to_string()));
        let r = call(&json!({"name": "log_time", "arguments": {}}), &off);
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"].as_str().unwrap().contains("turned this tool off"));
        let all = catalogue();
        assert_eq!(all.len(), list(&cfg(true)).len());
        assert!(all.iter().all(|t| !t.summary.is_empty() && !t.summary.ends_with('.')));
    }

    #[test]
    fn writes_are_refused_until_enabled() {
        let r = call(
            &json!({"name": "create_task", "arguments": {"name": "x"}}),
            &cfg(false),
        );
        assert_eq!(r["isError"], true);
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Allow agents to make changes")
        );
    }

    #[test]
    fn reads_and_unknown_tools_fail_cleanly_without_a_session() {
        let r = call(&json!({"name": "whoami"}), &cfg(false));
        assert_eq!(r["isError"], true);
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("signed in")
        );
        let r = call(&json!({"name": "drop_database"}), &cfg(true));
        assert_eq!(r["isError"], true);
    }

    #[test]
    fn builds_task_filters() {
        let d = task_domain(
            &json!({"assignee": "me", "project_id": "7", "top_level_only": true, "query": "bug"}),
            42,
        )
        .unwrap();
        let d = d.as_array().unwrap();
        assert!(d.contains(&json!(["user_ids", "in", [42]])));
        assert!(d.contains(&json!(["project_id", "=", 7])));
        assert!(d.contains(&json!(["parent_id", "=", false])));
        assert!(d.contains(&json!(["name", "ilike", "bug"])));
        assert!(d.contains(&json!(["state", "not in", ["1_done", "1_canceled"]])));
        let kids = task_domain(&json!({"parent_id": 9, "status": "all"}), 1).unwrap();
        assert_eq!(kids, json!([["parent_id", "=", 9]]));
        assert!(task_domain(&json!({"status": "weird"}), 1).is_err());
    }

    #[test]
    fn accepts_numbers_as_text_and_rejects_bad_dates() {
        assert_eq!(arg_int(&json!({"id": "12"}), "id"), Some(12));
        assert_eq!(arg_bool(&json!({"x": "true"}), "x"), Some(true));
        assert!(arg_date(&json!({"d": "next week"}), "d").is_err());
        assert_eq!(
            arg_date(&json!({"d": "2026-03-31"}), "d")
                .unwrap()
                .as_deref(),
            Some("2026-03-31")
        );
    }

    #[test]
    fn privacy_mode_preserves_numeric_subtask_assignee_ids() {
        let mut arguments = json!({"assignee_ids": [51]});
        privacy::restore(&mut arguments);

        assert_eq!(work_item_assignees(&arguments).unwrap(), vec![51]);
    }

    #[test]
    fn turns_html_into_plain_text() {
        assert_eq!(
            plain_text("<p>Fix &amp; ship</p><p>Second<br>line</p>"),
            "Fix & ship\nSecond\nline"
        );
    }
}
