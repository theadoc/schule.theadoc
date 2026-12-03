# Exploring the curriculum with an agent

An agent works through curriculum entries on its own. For each entry it researches how the topic is usually practised, writes down and scores ideas for interactive exercises against [the rubric](RUBRIC.md), builds the best ones as drafts over MCP, tries them in the preview and assigns curriculum entries. A teacher reviews the drafts in the workshop and decides what to publish; the agent cannot publish.

This folder is tooling for development. The deployed binary only contains files the Rust code embeds, so nothing here reaches the server.

## Setup

1. Create a separate teacher account so agent drafts stay out of real lists, for example `cargo run --locked -- teacher agent@example.org`, and start the service with `mise run dev`.
2. Add the MCP server to Claude Code under the name `schule` and sign in once as that account (see the main README): `claude mcp add --transport http schule http://localhost:3000/mcp`, then `/mcp` in a session. Headless runs reuse the sign-in for 30 days.

## Run

```sh
explore/topics.sh de-ni-gym-mathe-2015 outline-entry-53e34430738ceba0   # see which entries a node covers
mise run explore -- de-ni-gym-mathe-2015 outline-entry-53e34430738ceba0
```

Without an entry ID the run covers the whole curriculum. It processes the leaf entries one after another, each in a fresh session.

| Variable | Default | Meaning |
| --- | --- | --- |
| `EXPLORE_LIMIT` | `3` | entries per run |
| `EXPLORE_BUDGET` | `5` | maximum US dollars per entry |
| `EXPLORE_MODEL` | Claude Code's default | model for the sessions |
| `EXPLORE_RUN` | date, curriculum and node | name of the run folder; reuse it to continue a run |
| `SCHULE_MCP` | `schule` | name of the MCP server in Claude Code |

The agent may only use the schule.theadoc tools, web search and reading files, and may only write into its run folder.

## Results

Each run gets a folder in `runs/` (not committed): one notes file per entry with research, ideas, scores and a self-review, `INDEX.md` with one row per entry, and the session logs in `logs/`. An entry with a notes file is skipped, so a run can be repeated with the same `EXPLORE_RUN` to continue it; delete a notes file to redo that entry.

Start with a few entries and read everything before running more. Tighten [RUBRIC.md](RUBRIC.md) and [prompt.md](prompt.md) where the agent was too lenient with itself.
