#!/usr/bin/env bash
# Starts the two workflows that keep the graphs and the status up to date. GitHub starts those of
# a schedule hours late.
set -euo pipefail

repository=${REPOSITORY:-qhashofficial/pumpkin-callmap}
token=$(< "$CREDENTIALS_DIRECTORY/token")

for workflow in index probe; do
  # The token comes through stdin, because every user can read the arguments of a process.
  curl --fail --silent --show-error --max-time 20 --header @- --data '{"ref":"main"}' \
    "https://api.github.com/repos/$repository/actions/workflows/$workflow.yml/dispatches" \
    <<< "Authorization: Bearer $token"
done
