#!/usr/bin/env bash
# Asks a server and the program on this machine the same questions and compares the answers.
#
#   scripts/verify.sh ENDPOINT [COUNT] [SEED]
#
# ENDPOINT  is the address that clients use, https://…/v1
# COUNT     questions, 20 without it. Every other one goes to ENDPOINT/nodocs.
# SEED      a number. The same seed asks the same questions about the same graphs.
#
# Needs curl, jq and the `pumpkin-codegraph` in PATH of the version that the server runs. It
# downloads the published graphs, or takes them from the directory DATA if that is set.

set -euo pipefail

endpoint=${1:?the address of the server is missing}
count=${2:-20}
seed=${3:-${GITHUB_RUN_NUMBER:-$RANDOM}}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

get() {
  curl --fail --silent --show-error --max-time 15 --max-filesize 1000000 --retry 3 "$@"
}

status() {
  get "${endpoint%/v1}/status.json" > "$1"
}

status "$work/status.json"
theirs=$(jq -r .version "$work/status.json")
ours=$(pumpkin-codegraph --version | cut -d ' ' -f 2)
if [ "$theirs" != "$ours" ]; then
  echo "The server runs pumpkin-codegraph $theirs and this is $ours. Answers can only be compared between the same versions." >&2
  exit 1
fi

if [ -z "${DATA:-}" ]; then
  XDG_CACHE_HOME=$work/cache pumpkin-codegraph fetch > /dev/null
  DATA=$work/cache/pumpkin-codegraph/data
fi

# The published graphs without the releases that the server leaves out.
mkdir "$work/data"
ln -s "$(cd "$DATA" && pwd)"/{graphs,calls} "$work/data"
jq --slurpfile status "$work/status.json" '
  .releases |= map(select(.tag | IN($status[0].refs[].name)))
' "$DATA/index.json" > "$work/data/index.json"

# Only the same graph can give the same answer. The server may still wait for a new `master`.
jq -c --slurpfile status "$work/status.json" '
  .master + { tag: "master" }, .releases[]
  | select([.tag, .sha256, .calls] | IN($status[0].refs[] | [.name, .sha256, .call_map]))
' "$work/data/index.json" > "$work/same.jsonl"
if [ ! -s "$work/same.jsonl" ]; then
  echo "The server has none of the published graphs." >&2
  exit 1
fi
while read -r graph; do
  file=$(jq -r .commit <<< "$graph").json.gz
  # The functions of the call map, if there is one, are one more kind of names.
  if [ "$(jq .calls <<< "$graph")" != null ]; then gzip -dc "$work/data/calls/$file"; fi |
    jq '{ compiled: .definitions | map(.name[:128]) }' > "$work/compiled.json"
  gzip -dc "$work/data/graphs/$file" | jq -c --argjson graph "$graph" --slurpfile compiled "$work/compiled.json" '
    { ref: $graph.tag, commit: $graph.commit,
      names: (.nodes | group_by(.kind) | map({ (.[0].kind): map(.name[:128]) }) + $compiled | add) }'
done < "$work/same.jsonl" > "$work/names.jsonl"

pumpkin-codegraph mcp <<< '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' > "$work/tools.json"
jq -nc --argjson count "$count" --argjson seed "$seed" --slurpfile graphs "$work/names.jsonl" \
  --slurpfile status "$work/status.json" --slurpfile tools "$work/tools.json" '
  # The minimal standard generator, which gives the same numbers in every jq.
  def next: . * 48271 % 2147483647;
  def pick($number): .[$number % length];
  { fires: ["event"], packet: ["java_packet", "bedrock_packet"], wit: ["wit_function", "wit_type"],
    config: ["config"], command: ["command"], data: ["data_table"], calls: ["compiled"] } as $kinds
  # Old releases lack some kinds, and most versions have no call map.
  | ($graphs | map(.names | keys[]) | unique) as $there
  | def kinds: $kinds[.] // ($there - ["compiled"]) | map(select(IN($there[])));
  $tools[0].result.tools | map(select(.name | kinds != []))
  # The list of versions is the same only if all graphs are.
  | map(select(.name != "refs" or ($graphs | length) == ($status[0].refs | length))) as $tools
  | foreach range($count) as $i ($seed % 2147483646 + 1 | next; next | next | next;
      . as $a | next as $b | ($b | next) as $c
      | $tools[$i % ($tools | length)] as { $name, $inputSchema }
      | if $name == "refs" then {}
        elif $name == "diff" then
          { from: ($graphs | pick($a) | .ref), to: ($graphs | pick($b) | .ref) }
          + ($inputSchema.properties.section.enum + [null] | pick($c) | if . then { section: . } else {} end)
        else
          ($name | kinds | pick($b)) as $kind
          | ($graphs | map(select(.names[$kind])) | pick($a)) as $graph
          | { query: ($graph.names[$kind] | pick($c)), ref: $graph.ref }
          + if $name == "calls" then
              { base: $graph.commit }
              + ($inputSchema.properties.direction.enum + [null] | pick($b) | if . then { direction: . } else {} end)
            else {} end
        end
      | { jsonrpc: "2.0", id: $i, method: "tools/call", params: { $name, arguments: . } })
' > "$work/questions.jsonl"

ask() {
  local path=$1 option=$2 rest=$3 question
  jq -c "select(.id % 2 == $rest)" "$work/questions.jsonl" > "$work/part.jsonl"
  # shellcheck disable=SC2086
  pumpkin-codegraph mcp --data "$work/data" $option < "$work/part.jsonl" >> "$work/ours.jsonl"
  while read -r question; do
    get --data "$question" --header "Content-Type: application/json" \
      --header "Accept: application/json, text/event-stream" "$endpoint$path" >> "$work/theirs.jsonl" || true
    echo >> "$work/theirs.jsonl"
  done < "$work/part.jsonl"
}
ask "" "" 0
ask /nodocs --no-docs 1

status "$work/after.json"
if ! cmp -s <(jq .refs "$work/status.json") <(jq .refs "$work/after.json"); then
  echo "The server took over new graphs in the meantime. Once more."
  rm -rf "$work"
  exec "$0" "$endpoint" "$count" "$seed"
fi

echo "Seed $seed, graphs $(jq -rs 'map("\(.tag) \(.sha256[:16])") | join(", ")' "$work/same.jsonl")"
jq -nr --slurpfile questions "$work/questions.jsonl" --slurpfile ours "$work/ours.jsonl" \
  --slurpfile theirs "$work/theirs.jsonl" '
  def by_id: map({ (.id | tostring): .result }) | add;
  ($ours | by_id) as $ours | ($theirs | by_id // {}) as $theirs
  | [$questions[] | { asked: .params, same: ($ours["\(.id)"] != null and $ours["\(.id)"] == $theirs["\(.id)"]) }]
  | (.[] | "\(if .same then "same     " else "DIFFERENT" end)  \(.asked.name) \(.asked.arguments | map(tostring) | join(" "))"),
    "\(map(select(.same)) | length) of \(length) answers are the same"
' | tee "$work/result.txt"
[ "$(jq -s length "$work/questions.jsonl")" = "$(grep -c '^same ' "$work/result.txt")" ]
