#!/usr/bin/env bash
# Puts the newest published graphs where the server looks for them.
set -euo pipefail

data=${DATA_REPOSITORY:-https://github.com/qhashofficial/pumpkin-codegraph}
pumpkin=https://github.com/Pumpkin-MC/Pumpkin
tool=$(dirname "$(readlink -f "$0")")/pumpkin-codegraph
export GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0

cd "$STATE_DIRECTORY"

newest() {
  timeout 60 git ls-remote --exit-code "$1" "refs/heads/$2" | cut -f 1
}

# With this the server knows whether its graph of `master` is behind.
if commit=$(newest "$pumpkin" master); then
  echo "$commit" > pumpkin-master.new
  mv pumpkin-master.new pumpkin-master
fi

# Somebody chose the graphs by hand.
[ ! -e pin ] || exit 0

commit=$(newest "$data" data)
[ "$(readlink current || true)" != "releases/$commit" ] || exit 0

if [ ! -d "releases/$commit" ]; then
  # The same program would refuse the same graphs again.
  attempt="$commit $tool"
  [ "$(cat refused 2> /dev/null || true)" != "$attempt" ] || exit 0

  rm -rf new
  git -c transfer.fsckObjects=true -c core.symlinks=false \
    clone --quiet --depth=1 --single-branch --branch=data -- "$data" new
  commit=$(git -C new rev-parse HEAD)
  rm -rf new/.git
  if ! "$tool" verify-data new; then
    echo "$attempt" > refused
    echo "The graphs of $commit are refused, the old ones stay." >&2
    exit 1
  fi
  mkdir -p releases
  mv -T new "releases/$commit"
fi

ln -sfn "releases/$commit" current.new
mv -T current.new current
echo "Now serving releases/$commit."

# Keep five to go back to.
touch "releases/$commit"
ls -1t releases | tail -n +6 | while read -r old; do
  rm -rf "releases/${old:?}"
done
