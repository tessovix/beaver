#!/usr/bin/env bash
# Smoke test of the container setup. It needs Docker with Compose, curl, and python3.
# It uses a temporary home with invented files. It removes its containers, volumes, and image.
# Usage: scripts/docker-smoke.sh   (SMOKE_PORT and SMOKE_UI_PORT change the ports)
set -euo pipefail
cd "$(dirname "$0")/.."

tmp="$(mktemp -d)"
project="beaver-smoke-$$-$RANDOM"
# Docker keeps its own files in the real home directory.
export DOCKER_CONFIG="${DOCKER_CONFIG:-$HOME/.docker}"
export HOME="$tmp/home"
BEAVER_UID="$(id -u)"
BEAVER_GID="$(id -g)"
export BEAVER_UID BEAVER_GID
export BEAVER_PORT="${SMOKE_PORT:-47310}"
export BEAVER_UI_PORT="${SMOKE_UI_PORT:-47311}"
unset BEAVER_CLAUDE_DIR BEAVER_CODEX_DIR BEAVER_OPENCODE_DIR

proxy="http://127.0.0.1:$BEAVER_PORT"
ui="http://127.0.0.1:$BEAVER_UI_PORT"
token=""

compose() { docker compose -p "$project" -f compose.yaml "$@"; }
agents() { compose -f compose.agents.yaml "$@"; }

cleanup() {
  local status=$?
  if [[ $status -ne 0 ]]; then
    compose logs --no-color beaver 2>&1 | sed -E 's/#token=[0-9a-f]+/#token=REDACTED/' >&2 || true
  fi
  agents down --volumes --remove-orphans --rmi local >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT

fail() {
  echo "docker smoke: $*" >&2
  exit 1
}

# equal WHAT EXPECTED ACTUAL
equal() {
  [[ "$2" == "$3" ]] || fail "$1: expected '$2', got '$3'"
}

http() { curl --silent --noproxy '*' --max-time 5 "$@"; }
status_of() { http --output /dev/null --write-out '%{http_code}' "$@"; }

# get PATH
get() { http --header "x-beaver-token: $token" "$ui$1"; }

# post PATH BODY [more curl options]
post() {
  local path="$1" body="$2"
  shift 2
  http --header "x-beaver-token: $token" --header "Origin: $ui" \
    --header "Content-Type: application/json" --data "$body" "$@" "$ui$path"
}

post_status() { post "$1" "$2" --output /dev/null --write-out '%{http_code}'; }

# json EXPRESSION: reads JSON from standard input as `d`.
json() { python3 -I -c "import json, sys; d = json.load(sys.stdin); print($1)"; }

states() { get /api/agents | json '" ".join(a["state"] for a in d["agents"])'; }

wait_ready() {
  local reply="" _
  for _ in $(seq 60); do
    reply="$(http "$proxy/_beaver/health" || true)"
    token="$(compose logs --no-color beaver 2>/dev/null |
      grep -oE "$ui/#token=[0-9a-f]{64}" | tail -n 1 | sed 's/.*#token=//' || true)"
    [[ "$reply" == ok && -n "$token" ]] && return
    sleep 1
  done
  [[ "$reply" == ok ]] || fail "the proxy does not answer"
  fail "the logs have no address with a token"
}

# apply_plan REMOVE: previews the change of Claude Code, then confirms it.
apply_plan() {
  local plan body
  plan="$(post /api/agents/preview "{\"agent\": \"claude-code\", \"remove\": $1}")"
  body="$(json "json.dumps({'agent': 'claude-code', 'remove': '$1' == 'true',
    'before': d['before'], 'after': d['after']})" <<<"$plan")"
  equal "apply, remove=$1" 200 "$(post_status /api/agents/apply "$body")"
}

claude_value() {
  python3 -I -c 'import json, sys
d = json.load(open(sys.argv[1]))
print(d.get("env", {}).get("ANTHROPIC_BASE_URL", ""), d.get("apiKeyHelper", ""))' \
    "$HOME/.claude/settings.json"
}

# The names, modes, owners, and contents of the agent files.
snapshot() {
  (
    cd "$HOME"
    find .claude .codex .config/opencode -printf '%p %y %m %U\n' | sort
    find .claude .codex .config/opencode -type f -exec sha256sum {} + | sort
  )
}

# Invented files.
mkdir -p "$HOME/.claude/projects/demo" "$HOME/.codex" "$HOME/.config/opencode"
echo '{"apiKeyHelper": "/bin/true"}' >"$HOME/.claude/settings.json"
echo 'model = "demo-model"' >"$HOME/.codex/config.toml"
echo '{"theme": "demo"}' >"$HOME/.config/opencode/opencode.json"
printf '{"type": "assistant", "sessionId": "demo-session", "requestId": "r1", "timestamp": "%s",
"cwd": "/demo", "message": {"id": "m1", "model": "demo-model", "content": [],
"usage": {"input_tokens": 10, "output_tokens": 2}}}' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" |
  tr -d '\n' >"$HOME/.claude/projects/demo/session.jsonl"
cp "$HOME/.claude/settings.json" "$tmp/claude-original.json"
before="$(snapshot)"

echo "docker smoke: default mode"
compose up --detach --build
wait_ready
equal "page" 200 "$(status_of "$ui/")"

container="$(compose ps --quiet beaver)"
# shellcheck disable=SC2016 # The format is for Docker, not for the shell.
format='{{range .NetworkSettings.Ports}}{{range .}}{{.HostIp}}:{{.HostPort}}{{println}}{{end}}{{end}}'
bound="$(docker inspect --format "$format" "$container" | sed '/^$/d' | sort)"
want="$(printf '127.0.0.1:%s\n' "$BEAVER_PORT" "$BEAVER_UI_PORT" | sort)"
equal "published ports" "$want" "$bound"

# The health route is first: it sends nothing to a provider if the check fails.
for url in "$proxy/_beaver/health" "$proxy/v1/models" "$ui/" "$ui/api/summary"; do
  equal "foreign host at $url" 403 "$(status_of --header 'Host: evil.example' "$url")"
done

equal "log mount" 1 "$(get '/api/summary?days=7' | json 'd["totals"]["requests"]')"
equal "agent states" "manual manual manual" "$(states)"
body='{"agent": "codex", "remove": false}'
equal "preview" 403 "$(post_status /api/agents/preview "$body")"
body="{\"agent\": \"codex\", \"remove\": false, \"before\": null, \"after\": \"$proxy/v1\"}"
equal "apply" 403 "$(post_status /api/agents/apply "$body")"
equal "autostart" 403 "$(post_status /api/autostart '{"on": true}')"
if compose exec -T beaver beaver setup codex >"$tmp/setup.log" 2>&1; then
  fail "beaver setup changed a file that is not mounted"
fi
grep -q 'openai_base_url' "$tmp/setup.log" || fail "beaver setup does not show the line to add"
equal "host files" "$before" "$(snapshot)"
compose down

# Docker Desktop makes a missing directory, so only Docker Engine can refuse it.
system="$(docker info --format '{{.OperatingSystem}}')"
if [[ "$system" == "Docker Desktop"* ]]; then
  echo "docker smoke: SKIPPED on Docker Desktop: a missing agent directory"
else
  echo "docker smoke: a missing agent directory"
  if (
    export BEAVER_CODEX_DIR="$tmp/missing"
    agents up --detach >/dev/null 2>&1
  ); then
    fail "the start passed with a missing agent directory"
  fi
  [[ ! -e "$tmp/missing" ]] || fail "Docker made the missing agent directory"
  agents down
fi

echo "docker smoke: agents mode"
agents up --detach
wait_ready
equal "agent states" "not_connected not_connected not_connected" "$(states)"
equal "log mount" 1 "$(get '/api/summary?days=7' | json 'd["totals"]["requests"]')"
if compose exec -T beaver touch /home/beaver/.claude/projects/demo/new >/dev/null 2>&1; then
  fail "the log directory is not read-only"
fi

apply_plan false
equal "connected file" "$proxy /bin/true" "$(claude_value)"
equal "file owner" "$BEAVER_UID" "$(stat -c %u "$HOME/.claude/settings.json")"
backup="$HOME/.claude/settings.json.beaver-bak"
cmp "$tmp/claude-original.json" "$backup" || fail "the backup is not the old file"
equal "backup owner" "$BEAVER_UID" "$(stat -c %u "$backup")"

apply_plan true
equal "removed file" " /bin/true" "$(claude_value)"
equal "agent states" "not_connected not_connected not_connected" "$(states)"

echo "docker smoke: passed"
