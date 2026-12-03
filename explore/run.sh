#!/usr/bin/env bash
# Sends one headless Claude Code session per curriculum entry through the
# stages in explore/prompt.md. See explore/README.md.
#
#   explore/run.sh de-ni-gym-mathe-2015 [ENTRY-ID]
set -euo pipefail
shopt -s nullglob

usage="usage: $0 CURRICULUM [ENTRY-ID]"
curriculum=${1:?$usage}
node=${2:-}
limit=${EXPLORE_LIMIT:-3}
budget=${EXPLORE_BUDGET:-5}
server=${SCHULE_MCP:-schule}
cd "$(dirname "$0")/.."

run=explore/runs/${EXPLORE_RUN:-$(date +%F)-$curriculum${node:+-${node: -8}}}
mkdir -p "$run/logs"
template=$(<explore/prompt.md)
model=()
[[ -n ${EXPLORE_MODEL:-} ]] && model=(--model "$EXPLORE_MODEL")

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
  echo "start  $path"
  prompt=${template//'{{CURRICULUM}}'/$curriculum}
  prompt=${prompt//'{{ENTRY}}'/$entry}
  prompt=${prompt//'{{PATH}}'/$path}
  prompt=${prompt//'{{NOTES}}'/$notes}
  if claude -p "$prompt" "${model[@]}" \
    --max-budget-usd "$budget" \
    --allowedTools "mcp__$server" WebSearch WebFetch Read "Write($run/**)" "Edit($run/**)" \
    --output-format stream-json --verbose </dev/null >"$run/logs/$entry.jsonl"; then
    echo "done   $path"
  else
    echo "failed $path (see $run/logs/$entry.jsonl)" >&2
  fi
  done=$((done + 1))
  index
done < <(explore/topics.sh "$curriculum" "$node")

index
echo "Results: $run/INDEX.md"
