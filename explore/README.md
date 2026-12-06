# Exploring the curriculum with an agent

An agent works through curriculum entries on its own. For each entry it researches how the topic is usually practised, writes down and scores ideas for interactive exercises against [the rubric](RUBRIC.md), builds the best ones as drafts over MCP, tries them in the preview and assigns curriculum entries. A teacher reviews the drafts in the workshop and decides what to publish; the agent cannot publish.

This folder is tooling for development. The deployed binary only contains files the Rust code embeds, so nothing here reaches the server.

## Setup

1. Create a separate teacher account so agent drafts stay out of real lists, for example `cargo run --locked -- teacher agent@example.org`, and start the service with `mise run dev notunnel`.
2. Connect your agent to the workshop as that account. Headless runs reuse the sign-in for 30 days.

   - Claude Code uses `claude mcp add --transport http schule http://localhost:3000/mcp`, followed by `/mcp` in a session.
   - Codex uses `codex mcp add schule --url http://localhost:3000/mcp`, followed by `codex mcp login schule`.

## Run

```sh
explore/topics.sh de-ni-gym-mathe-2015 outline-entry-53e34430738ceba0   # see which entries a node covers
mise run explore -- de-ni-gym-mathe-2015 outline-entry-53e34430738ceba0
EXPLORE_AGENT=codex mise run explore -- de-ni-gym-mathe-2015 outline-entry-53e34430738ceba0
```

Without an entry ID the run covers the whole curriculum. It processes the leaf entries one after another, each in a fresh session.

| Variable | Default | Meaning |
| --- | --- | --- |
| `EXPLORE_AGENT` | `claude` | command-line agent, `claude` or `codex` |
| `EXPLORE_LIMIT` | `3` | entries per run |
| `EXPLORE_BUDGET` | `5` for Claude Code | maximum US dollars per entry in Claude Code; leave unset with Codex |
| `EXPLORE_MODEL` | selected agent's default | model for the sessions |
| `EXPLORE_RUN` | date, curriculum and node | name of the run folder; reuse it to continue a run |
| `SCHULE_MCP` | `schule` | name of the MCP server in the selected agent's configuration |

Both launchers preapprove the workshop tools used for research, draft creation, file writes, preview and curriculum placement for that invocation. Claude Code uses `dontAsk` with explicit tool permissions and writes its notes in the run folder. Codex runs with live web search and a read-only filesystem sandbox, and the runner saves its final response as notes. The Codex approval settings apply to the selected workshop server.

## Results

Each run gets a folder in `runs/` (not committed): one notes file per entry with research, ideas, scores and a self-review, `INDEX.md` with one row per entry, and the session logs in `logs/`. An entry with a notes file is skipped, so a run can be repeated with the same `EXPLORE_RUN` to continue it; delete a notes file to redo that entry.

Start with a few entries and read everything before running more. Tighten [RUBRIC.md](RUBRIC.md) and [prompt.md](prompt.md) where the agent was too lenient with itself.

To compare a revised prompt or rubric on the same entry, use a fresh `EXPLORE_RUN` name so the runner processes it again. If `web/contract.md` changed, restart the local service with `mise run dev notunnel` before the run. The service embeds the contract at build time.
