#!/usr/bin/env bash
# Start the local service. `notunnel` serves it on localhost, enough for the
# workshop and terminal coding agents. `tunnel` puts it behind two Cloudflare
# quick tunnels, so claude.ai or ChatGPT can connect over MCP and embed the
# chat preview. Workshop and exercises need distinct public HTTPS hostnames,
# hence two tunnels, and the server must know them before it starts.
set -euo pipefail

cd "$(dirname "$0")/.."

case ${1:-} in
  notunnel) exec cargo run --locked ;;
  tunnel) ;;
  *)
    echo "Usage: mise run dev tunnel|notunnel" >&2
    exit 2
    ;;
esac

command -v cloudflared >/dev/null || {
  echo "cloudflared is not installed: https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/" >&2
  exit 1
}

# The tunnels point at their own ports; localhost:3000 stays local, as in
# notunnel, and both are served by the same process.
teacher_port=3100
lesson_port=3101
binary=target/debug/schule-theadoc
cargo build --locked

logs=$(mktemp -d)
pids=()
cleanup() {
  trap - EXIT INT TERM
  ((${#pids[@]})) && kill "${pids[@]}" 2>/dev/null || true
  wait 2>/dev/null || true
  rm -rf "$logs"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# Start a quick tunnel to a local port and store its public URL in $url.
# No command substitution: a subshell would lose the PID for cleanup.
tunnel() {
  local port=$1 log="$logs/tunnel-$1.log"
  url=""
  # An empty config keeps a named-tunnel ~/.cloudflared/config.yml out of the way.
  cloudflared tunnel --no-autoupdate --config /dev/null --url "http://127.0.0.1:$port" >"$log" 2>&1 &
  pids+=($!)
  for _ in $(seq 60); do
    url=$(grep -oE 'https://[a-z0-9-]+\.trycloudflare\.com' "$log" | head -n1 || true)
    [[ -n $url ]] && break
    kill -0 "${pids[-1]}" 2>/dev/null || break
    sleep 0.5
  done
  if [[ -z $url ]]; then
    echo "Tunnel for port $port did not start:" >&2
    cat "$log" >&2
    return 1
  fi
}

echo "Starting tunnels …"
tunnel "$teacher_port"
teacher=$url
tunnel "$lesson_port"
lesson=$url

THIA_TEACHER_ORIGIN=$teacher \
THIA_LESSON_ORIGIN=$lesson \
THIA_TEACHER_BIND=127.0.0.1:$teacher_port \
THIA_LESSON_BIND=127.0.0.1:$lesson_port \
THIA_LOCAL_TEACHER_BIND=127.0.0.1:3000 \
THIA_LOCAL_LESSON_BIND=127.0.0.1:3001 \
  "$binary" &
pids+=($!)
server=${pids[-1]}

# New quick-tunnel hostnames take a few seconds to appear in DNS. Resolve over
# Cloudflare's DoH, so a local resolver can't cache the early "no such host".
# claude.ai and ChatGPT reach the tunnel from their servers, not through it.
status() {
  curl -s -o /dev/null -w '%{http_code}' --max-time 5 --doh-url https://1.1.1.1/dns-query "$1"
}
echo "Waiting until the tunnels are reachable …"
reachable=""
for _ in $(seq 90); do
  kill -0 "$server" 2>/dev/null || { echo "The server exited." >&2; exit 1; }
  if [[ $(status "$teacher/login") == 200 && $(status "$lesson/player.js") == 200 ]]; then
    reachable=1
    break
  fi
  sleep 1
done
[[ -n $reachable ]] || echo "Not reachable yet; the tunnels may need a little longer." >&2

cat <<EOF

  Local      http://localhost:3000/workshop
  Workshop   $teacher/workshop
  Exercises  $lesson
  MCP        $teacher/mcp

  Add the MCP address as a custom connector in claude.ai (Settings → Connectors)
  or ChatGPT (developer mode). Quick-tunnel hostnames change on every start, so
  add the connector again each time and remove the old one.
  Both workshops show the same drafts and update live; each needs its own sign-in.
  No teacher account yet? cargo run --locked -- teacher you@example.org

  Ctrl+C stops the server and both tunnels.

EOF

wait "$server"
