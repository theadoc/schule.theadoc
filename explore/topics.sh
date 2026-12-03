#!/usr/bin/env bash
# Lists the leaf entries of a bundled curriculum, optionally below one node.
# Prints one line per entry: ID, a tab, and the breadcrumb.
#
#   explore/topics.sh de-ni-gym-mathe-2015 [ENTRY-ID]
set -euo pipefail

usage="usage: $0 CURRICULUM [ENTRY-ID]"
curriculum=${1:?$usage}
root=${2:-}
file="$(dirname "$0")/../curricula/$curriculum.json"
[[ -f $file ]] || { echo "No curriculum $curriculum in curricula/." >&2; exit 1; }

jq -r --arg root "$root" '
  .entries as $e
  | (reduce $e[] as $x ({}; .[$x.id] = $x)) as $by
  | (reduce $e[] as $x ({}; if $x.parent then .[$x.parent] = true else . end)) as $parents
  | def trail($id): if $id == null then [] else trail($by[$id].parent) + [$by[$id].label] end;
    def under($id): $root == "" or $id == $root or ($by[$id].parent != null and under($by[$id].parent));
    $e[] | select($parents[.id] | not) | select(under(.id))
    | "\(.id)\t\(trail(.id) | join(" › "))"' "$file"
