#!/usr/bin/env bash
# Sends one headless agent session per curriculum entry through the
# stages in explore/prompt.md. See explore/README.md.
#
#   explore/run.sh de-ni-gym-mathe-2015 [ENTRY-ID]
set -euo pipefail
shopt -s nullglob

usage="usage: $0 CURRICULUM [ENTRY-ID]"
curriculum=${1:?$usage}
node=${2:-}
limit=${EXPLORE_LIMIT:-3}
agent=${EXPLORE_AGENT:-claude}
budget=${EXPLORE_BUDGET:-5}
server=${SCHULE_MCP:-schule}
workshop_tools=(find_topics new_draft open_draft read_file write_file check preview set_placements)
cd "$(dirname "$0")/.."

case "$agent" in
  claude|codex) ;;
  *) echo "Invalid EXPLORE_AGENT: $agent (expected claude or codex)" >&2; exit 2 ;;
esac
command -v "$agent" >/dev/null || { echo "$agent is not installed or on PATH." >&2; exit 1; }
if [[ $agent == codex && -n ${EXPLORE_BUDGET:-} ]]; then
  echo "EXPLORE_BUDGET only applies to Claude Code. Unset it to run Codex." >&2
  exit 2
fi

run=explore/runs/${EXPLORE_RUN:-$(date +%F)-$curriculum${node:+-${node: -8}}}
mkdir -p "$run/logs"
template=$(<explore/prompt.md)
model=()
[[ -n ${EXPLORE_MODEL:-} ]] && model=(--model "$EXPLORE_MODEL")

run_agent() {
  local prompt=$1 notes=$2
  if [[ $agent == claude ]]; then
    local claude_server=${server//[^a-zA-Z0-9_-]/_}
    local claude_tools=("${workshop_tools[@]/#/mcp__${claude_server}__}")
    claude -p "$prompt" "${model[@]}" \
      --max-budget-usd "$budget" \
      --permission-mode dontAsk \
      --allowedTools "${claude_tools[@]}" WebSearch WebFetch Read "Write($run/**)" "Edit($run/**)" \
      --output-format stream-json --verbose
    return
  fi

  local report="$run/logs/${notes##*/}"
  : >"$report" || return
  local enabled_tools
  enabled_tools=$(printf '"%s",' "${workshop_tools[@]}")
  codex --ask-for-approval never --search exec --sandbox read-only --json \
    -c "mcp_servers.$server.enabled_tools=[${enabled_tools%,}]" \
    -c "mcp_servers.$server.default_tools_approval_mode=\"approve\"" \
    "${model[@]}" --output-last-message "$report" \
    "$prompt" || return
  if ! awk -v entry="${notes##*/}" '
    NR == 1 && $0 == "---" { header = 1 }
    NR == 2 && $0 == "entry: " substr(entry, 1, length(entry) - 3) { matches = 1 }
    NR == 7 && $0 == "---" { closed = 1 }
    END { exit !(header && matches && closed && NR > 7) }
  ' "$report"; then
    echo "Codex returned an invalid report (see $report)." >&2
    return 1
  fi
  mv -- "$report" "$notes"
}

index() {
  {
    echo "| Entry | Idea | Score | Drafts | Verdict |"
    echo "| --- | --- | --- | --- | --- |"
    for notes in "$run"/*.md; do
      [[ $notes == "$run/INDEX.md" ]] && continue
      awk -F': ' 'NR == 1 && $0 != "---" { exit }
        NR > 1 && $0 == "---" { printf "| %s | %s | %s | %s | %s |\n", v["entry"], v["idea"], v["score"], v["drafts"], v["verdict"]; exit }
        NR > 1 { key = $1; sub(/^[^:]*: /, ""); v[key] = $0 }' "$notes"
    done
  } >"$run/INDEX.md"
}

done=0
while IFS=$'\t' read -r entry path; do
  ((done < limit)) || break
  notes=$run/$entry.md
  if [[ -s $notes ]]; then
    echo "skip   $path (notes exist)"
    continue
  fi
  echo "start  $path ($agent)"
  prompt=${template//'{{CURRICULUM}}'/$curriculum}
  prompt=${prompt//'{{ENTRY}}'/$entry}
  prompt=${prompt//'{{PATH}}'/$path}
  if [[ $agent == codex ]]; then
    delivery="Return the complete notes as your final response, starting with the raw YAML header in stage 7. Do not wrap the report in a code fence. Use only the $server MCP server, web search, and local file reads."
  else
    delivery="Write the complete notes to $notes."
  fi
  prompt=${prompt//'{{NOTES}}'/$delivery}
  if run_agent "$prompt" "$notes" </dev/null >"$run/logs/$entry.jsonl"; then
    echo "done   $path"
  else
    echo "failed $path (see $run/logs/$entry.jsonl)" >&2
  fi
  done=$((done + 1))
  index
done < <(explore/topics.sh "$curriculum" "$node")

index
echo "Results: $run/INDEX.md"
