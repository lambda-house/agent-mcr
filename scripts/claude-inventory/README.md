# Compare Claude startup context offline

Run with Python 3 and local Claude Code JSONL files in baseline-first order.

```sh
python3 scripts/claude-inventory/inventory.py baseline.jsonl curated.jsonl
python3 -B -m unittest discover -s scripts/claude-inventory
```

Use fresh sessions with the same model, Claude version, task and working
directory. Compare several launches and check pending server counts. A server
that loads late can shift its overhead to a later request. Check that the task
still succeeds and the required skills and tools remain available separately.

Before the first main request, `deferred` counts all added tool names and
`mcp_instruction_chars` sums all added instruction blocks across deltas.
Repeated additions count again. `pending_servers` uses the last reported
list, including an empty one. First input comes directly from token usage.

Output is a tab-separated table of counts with one numbered column per file.
No network, SDK or model is involved. Keep the transcripts private. Paths,
names and content are omitted from results and error messages.

- `first_input` adds uncached input, cache reads and cache writes on the first
  main-session response with recorded usage. Delta is relative to run 1.
- Skills, deferred entries and pending servers come from initial Claude
  attachments. Tool definitions and system text use the main request shape
  referenced by that response. Character counts include compact JSON for
  tools and plain text for other fields. They do not measure token savings.
- Peak recorded input, distinct responses and compaction boundaries cover
  the whole file, including resumed work. Only an explicit result record
  supplies `last_result_usd`. Native session logs often omit cost.
- Missing optional metrics are absent or shown as `-`. Incomplete usage or
  malformed JSON fails the comparison. Use complete files. Tested with
  Claude Code 2.1.351.

## Claude startup inventory

MCR starts Claude Code with a smaller set of built-in tools for both ordinary sessions and roles without an explicit tool list. This applies on relaunch too. MCR requests Read, Bash, Edit, Write, ToolSearch, AskUserQuestion, TaskCreate, TaskGet, TaskList, TaskUpdate, TaskStop, SendMessage, TodoWrite, Skill, Agent, EnterPlanMode and ExitPlanMode. Windows also requests PowerShell, Glob and Grep. The client decides which of these tools are available. Other built-ins such as WebSearch, WebFetch and NotebookEdit need an explicit selection. External MCP servers and skills keep their existing settings.

For a comparison, use a control role with `permissions.only: [default]` and an otherwise identical role with `only` omitted. Start both directly under the root Supervisor so a parent list cannot narrow the result. Keep MCP settings identical. Older MCR versions cannot load roles or pinned profiles containing the optional `inventory` field.

In Settings → Roles, **Startup inventory** changes discovery for a Claude role. Use a fresh conversation to compare the first request. A resumed conversation may keep an earlier system prompt. For example, a coding role that needs no external MCP servers can include these fields alongside its existing permissions.

```yaml
inventory:
  harness_mcp_only: true
  skills_off: [example-skill]
  plugins_off: [example-plugin@example-marketplace]
```

- `harness_mcp_only` passes `--strict-mcp-config`. MCR supplies its own server, memory when connected and the Supervisor server for the Supervisor. The auto-mode command line omits grants for external servers. An external server listed under `mcp` conflicts with this option.
- `skills_off` sets named Claude skills to `off` using `skillOverrides`. Marketplace plugins have their own `plugins_off` list, translated to `enabledPlugins` entries set to false. Newly installed skills and plugins can still appear. The harness writes overrides into a settings file named by the hash of its contents so overlapping sessions retain their own hooks and permissions.
- `disable_skills: true` passes `--disable-slash-commands`, including for the harness's own skills. The MCR guide remains available over MCP. A required skill cannot also be disabled.
- `permissions.only` restricts Claude's built-in tools via `--tools`. Omit the key for the compact set. Use `[default]` for Claude’s full standard set. Explicit parent and child lists intersect by name, so combining a parent’s `[default]` with a child’s named tools can leave the child with no built-ins. An empty list disables built-ins. Keep the tools a role needs for discovery and plan approval.

These controls use Claude Code's [CLI](https://code.claude.com/docs/en/cli-reference) and [skill settings](https://code.claude.com/docs/en/skills). Managed policy and the installed client determine what actually loads. The `skills` and `mcp` lists still describe expectations. They do not select an inventory or grant permissions. The root Supervisor’s direct executors use their own inventory. Below that level, a profiled creator’s restrictions accumulate for executors. An incompatible agent or conflicting requirement refuses the launch. For mixed-agent tracks, apply these options to individual Claude workers.
