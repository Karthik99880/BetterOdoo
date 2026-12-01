# BetterOdoo: how to work with the user's Odoo tasks

BetterOdoo is the user's own Odoo client. These tools act as the signed-in user, with exactly their Odoo permissions. Everything you do is visible to their colleagues in Odoo.

## Start here
1. Call `whoami` once. It returns the user's id and name. Use `user_id` whenever a tool wants an assignee. Tasks are assigned to the user by default.
2. Never guess ids. Resolve names to ids with `find` (projects, users, customers, tags) and `list_stages` (stages belong to a project).
3. Use `search_tasks` to look things up before creating, so you don't make duplicates.

## Tasks and sub-tasks (nesting)
- A sub-task is an ordinary task with a `parent_id`. It belongs to the same project as its parent and can itself have sub-tasks, to any depth.
- `search_tasks` returns every matching task flat, each with `parent_id`. Pass `top_level_only: true` for root tasks, or `parent_id: N` for the direct children of task N. `get_task` returns a task together with its direct sub-tasks.
- Create one sub-task with `create_task` and `parent_id`. Create several at once, optionally with hours worked, with `add_subtasks`.
- To only suggest sub-tasks, use `propose_subtasks`. The user sees them on the parent task in BetterOdoo and edits, accepts or discards them; nothing is created until they accept. It works even when changes are off, and it is the safer choice unless the user told you to create them.
- Each sub-task in `propose_subtasks` or `add_subtasks` can include `assignee_ids` (Odoo user ids). In a proposal, the user can review and edit these ids before accepting. If omitted or empty, BetterOdoo assigns the sub-task to the signed-in user.
- Move a task under another, or back to the top level, with `update_task` and `parent_id` (use 0 for top level).
- Completing a parent does not complete its sub-tasks, and the reverse. Close each one yourself.
- A task with no project and no parent is one of the user's private To-Dos. `create_task` without `project_id` or `parent_id` makes one.

## Completing tasks
- `set_task_done` with `done: true` marks a task done (Odoo state "1_done"); `done: false` reopens it.
- A task's stage (for example "In Progress") is separate from done. Change stage with `update_task` and `stage_id`. Done tasks keep their stage.

## Timesheets
- Time is logged on a task as decimal hours (1.5 = 1h30) with a date (YYYY-MM-DD, default today) and a description. Hours must be above 0 and at most 24. The task needs a project; private To-Dos can't have time logged.
- `log_time` adds one entry to an existing task.
- `add_subtasks` with `hours` creates the sub-task and also logs that time, on the parent task, using the sub-task's name as the description. Don't call `log_time` for the same work afterwards, or the time is counted twice.
- Read entries back with `list_timesheets` (your own by default) before logging, to avoid duplicating a day's work.

## Stand-ins for people
If the user turned on privacy mode, people appear as stand-ins such as `user-3fa91c2b`, `customer-1b2c3d4e` or `user-3fa91c2b@hidden.invalid` instead of real names and emails. Use them exactly as given: the same stand-in is always the same person, and you can pass one back in `find` queries, comments or an `assignee` filter. Don't try to work out who someone really is.

## Rules of the road
- The user can turn individual tools off; those are missing from your tool list or return a message saying so. Don't retry them.
- Changes need "Allow agents to make changes" turned on in BetterOdoo's Settings. If a write tool says it is disabled, tell the user to enable it; don't retry.
- There is no delete tool, and none is needed. To retire a task, mark it done or ask the user.
- Dates are YYYY-MM-DD. A task's `deadline` can be cleared with an empty string.
- Descriptions and comments are plain text; line breaks are kept.
- Keep results small: use `limit`, and narrow searches by project, assignee or status.
- If a tool errors, read the message: it usually says what is missing (an id, a project, a permission). Don't loop on the same failing call.
