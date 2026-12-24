#!/usr/bin/env bash
# Checks from outside that the index keeps up with Pumpkin and that the hosted endpoint offers
# what was published. Writes status.json for the site and fails if a check fails.
#
#   scripts/probe.sh DIR PUMPKIN [ENDPOINT]
#
# DIR       has index.json of the `data` branch with the time of its commit as `published_at`,
#           runs.json with the last runs, and previous.json, the status.json of the probe before
#           this one, if there was one
# PUMPKIN   is the newest commit of Pumpkin's master
# ENDPOINT  is the address that clients use, https://…/v1
#
# The `pumpkin-call` in PATH has to be the published version that the server says it runs.
# Without one the endpoint fails the check. An endpoint that has never passed is not online yet:
# that is no failure and does not count.

set -euo pipefail

verify=$(cd "$(dirname "$0")" && pwd)/verify.sh
cd "$1"
pumpkin=$2
endpoint=${3:-}

now=$(date +%s)
# GitHub starts scheduled runs late, so an index that is behind for less than this is normal.
index_late=$((2 * 60 * 60))
# The server looks for new graphs every few minutes.
server_late=$((30 * 60))
protocol=2026-07-28

[ -s previous.json ] || echo null > previous.json

get() {
  curl --fail --silent --show-error --max-time 10 --max-filesize 1000000 \
    --retry 2 --retry-delay 5 --retry-all-errors "$@"
}

# One MCP request without parameters. The answer goes to a file, its time in seconds to stdout.
ask() {
  local body
  body=$(jq -cn --arg method "$1" --arg protocol "$protocol" '{
    jsonrpc: "2.0", id: 1, method: $method,
    params: { _meta: {
      "io.modelcontextprotocol/protocolVersion": $protocol,
      "io.modelcontextprotocol/clientInfo": { name: "probe", version: "1" },
      "io.modelcontextprotocol/clientCapabilities": {}
    } }
  }')
  get --output "$2" --write-out '%{time_total}' --data "$body" \
    --header "Content-Type: application/json" --header "Accept: application/json, text/event-stream" \
    --header "MCP-Protocol-Version: $protocol" --header "Mcp-Method: $1" "$endpoint"
}

tools_hash() {
  jq -cjS '.result.tools' | shasum -a 256 | cut -d ' ' -f 1
}

reachable() {
  get "${endpoint%/v1}/healthz" > /dev/null &&
    get --output server.json "${endpoint%/v1}/status.json" &&
    jq -e '(.version | type == "string") and (.refs | length > 0)' server.json > /dev/null &&
    ask server/discover discover.json > /dev/null &&
    jq -e '.result.supportedVersions | length > 0' discover.json > /dev/null &&
    seconds=$(ask tools/list tools.json) &&
    jq -e '.result.tools | length > 0' tools.json > /dev/null
}

# The graphs and call maps behind the endpoint are the published ones. New ones may take a while.
published_graphs() {
  jq -e --slurpfile index index.json --argjson now "$now" --argjson late "$server_late" '
    $index[0] as { $master, $releases, $published_at }
    | ([$master + { tag: "master" }] + $releases | map({ (.tag): . }) | add) as $published
    | [.refs[] | . as $ref | $published[.name]
      | select([.commit, .sha256] != [$ref.commit, $ref.sha256] or
          # Version 0.0.0 of the server says nothing about call maps.
          ($ref | has("call_map")) and .calls != $ref.call_map)
      | $ref.name]
    | . == [] or $now - $published_at <= $late
  ' server.json > /dev/null
}

check_endpoint() {
  local failed=() seconds hash=null answers=null server=null
  if ! reachable; then
    failed=(reachable)
    seconds=null
  else
    server=$(jq -c '{ version, started_at, calls: ([.calls[] | numbers] | add) }' server.json)
    hash=$(tools_hash < tools.json)
    published_graphs || failed+=(data)
    if ! command -v pumpkin-call > /dev/null; then
      failed+=(version)
    else
      local list='{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
      local hello='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
      # A client reads the instructions before the tools.
      [ "$hash" = "$(pumpkin-call mcp <<< "$list" | tools_hash)" ] &&
        [ "$(jq .result.instructions discover.json)" = "$(pumpkin-call mcp <<< "$hello" | jq .result.instructions)" ] ||
        failed+=(tools)
      "$verify" "$endpoint" | tee verify.txt >&2 || failed+=(answers)
      # It ends with a line like "20 of 20 answers are the same".
      answers=$(sed -nE 's/^([0-9]+) of ([0-9]+) .*/{"same":\1,"asked":\2}/p' verify.txt | tail -n 1)
      : "${answers:=null}"
    fi
    hash="\"$hash\""
  fi
  jq -n --arg url "$endpoint" --argjson seconds "$seconds" --argjson tools_hash "$hash" \
    --argjson answers "$answers" --argjson server "$server" --argjson now "$now" \
    --slurpfile previous previous.json '
    ($previous[0].endpoint // {} | select(.url == $url) // {}) as $before
    | ($ARGS.positional == []) as $ok
    | ($ok or $before.launched == true) as $launched
    | {
        $url, $ok, $launched,
        since: (if $before.ok == $ok then $before.since else $now end),
        failed: $ARGS.positional,
        latency_ms: ($seconds | if . then . * 1000 | round else null end),
        $tools_hash, $answers, $server,
        days: ($before.days // []
          | . + if $launched then [{ day: ($now | todate[:10]), checks: 1, passed: (if $ok then 1 else 0 end) }] else [] end
          | group_by(.day)
          | map({ day: .[0].day, checks: (map(.checks) | add), passed: (map(.passed) | add) })
          | .[-30:])
      }' --args ${failed[@]+"${failed[@]}"}
}

if [ -n "$endpoint" ]; then check_endpoint > endpoint.json; else echo null > endpoint.json; fi

jq -n --arg pumpkin "$pumpkin" --argjson now "$now" --argjson late "$index_late" \
  --slurpfile index index.json --slurpfile previous previous.json \
  --slurpfile endpoint endpoint.json --slurpfile runs runs.json '
  $index[0].master.commit as $commit
  | (if $commit == $pumpkin then null
     elif $previous[0].index.commit == $commit then $previous[0].index.behind_since // $now
     else $now end) as $behind_since
  | { $commit, $pumpkin, $behind_since, ok: ($behind_since == null or $now - $behind_since <= $late) } as $index
  | $endpoint[0] as $endpoint
  | {
      schema: 1,
      checked_at: $now,
      ok: ($index.ok and ($endpoint == null or $endpoint.ok or ($endpoint.launched | not))),
      $index, $endpoint, runs: $runs[0]
    }' > status.json

jq -r '
  (if .index.ok then empty else "The index is behind Pumpkin since \(.index.behind_since | todate)." end),
  (.endpoint | select(. != null and (.ok | not))
    | "The endpoint \(if .launched then "failed" else "is not online yet" end): \(.failed | join(", ")).")
' status.json
jq -e .ok status.json > /dev/null
