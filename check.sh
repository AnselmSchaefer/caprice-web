#!/bin/bash
# Every check CI makes, and the only place they are written down: ci.yml calls this with a step's
# name, and a change is ready to push when `./check.sh` passes here.
#   ./check.sh              all of them (about 15 minutes, most of it the browser half)
#   ./check.sh desktop      tests fixtures clippy dependencies advisories
#   ./check.sh browser      api host build smoke
#   ./check.sh clippy ...   just those named
# It needs what ci.yml installs: rustup's toolchains, cargo-deny, trunk, wasm-bindgen, brotli, jq, and
# `npm ci` and `npx playwright-core install chromium` in web/.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

# The Rust the desktop half is checked with, fixed so that a new release never fails a change that
# has nothing to do with it (the browser's nightly is in web/build.sh). Change it here only, together
# with the count below: a new clippy finds other things.
RUST=1.99.1
# Clippy warnings there are already; more fails.
CLIPPY_WARNINGS_ALLOWED=15

tests() { cargo "+$RUST" test --locked; }

# The tests play each theme of themes/ from its source, never its module (R36): so the modules
# checked in must be what those sources build to, byte for byte.
fixtures() {
    local before
    before=$(sha256sum tests/fixtures/*)
    themes/build.sh
    [ "$before" = "$(sha256sum tests/fixtures/*)" ] || { echo "tests/fixtures was not what themes/ builds to; it is now: commit it"; return 1; }
}

clippy() {
    local out n
    out=$(cargo "+$RUST" clippy --locked --all-targets 2>&1) || { echo "$out"; echo "clippy failed"; return 1; }
    n=$(echo "$out" | grep -oE 'generated [0-9]+ warnings?' | grep -oE '[0-9]+' | sort -n | tail -1 || true)
    echo "clippy: ${n:-0} warnings, $CLIPPY_WARNINGS_ALLOWED allowed"
    [ "${n:-0}" -le "$CLIPPY_WARNINGS_ALLOWED" ] || { echo "$out"; return 1; }
}

# What a change can do wrong by itself (deny.toml): licences, sources, wildcards.
dependencies() { cargo deny --locked check bans licenses sources; }

# The advisories (known holes, crates withdrawn) against the dependencies in $1, one a line.
advisories_of() {
    local out try
    for try in 1 2 3; do
        out=$(cargo deny --manifest-path "$1/Cargo.toml" --locked --format json check advisories 2>&1 || true)
        # The summary comes last: without it the check did not run (the list could not be fetched).
        if echo "$out" | jq -Rse 'split("\n") | map(fromjson? | objects | .type) | index("summary") != null' > /dev/null; then
            echo "$out" | jq -Rr 'fromjson? | objects | select(.type == "diagnostic" and .fields.severity == "error") | .fields
                | ((.graphs // [])[0].Krate // {}) as $k | "\(.advisory.id // .code) \($k.name // "") (\(.message))"' | sort -u
            return
        fi
        [ "$try" = 3 ] || sleep 10
    done
    echo "$out" >&2
    echo "cargo deny could not check the advisories" >&2
    return 1
}

# Advisories are published, and crates withdrawn, on any day, whatever is being changed. So a change
# fails only for those it brings in; those its base has too are said, and are advisories.yml's to
# report (it opens an issue, once a day). The base is $CAPRICE_BASE: `none` fails for any.
advisories() {
    local base=${CAPRICE_BASE:-origin/main} found old="" new known at
    found=$(advisories_of .)
    [ -n "$found" ] || { echo "no advisories"; return; }
    if [ "$base" != none ]; then
        [ -n "${CAPRICE_BASE:-}" ] || base=$(git merge-base HEAD "$base")
        at=$(mktemp -d)
        git worktree add --quiet --detach "$at" "$base"
        old=$(advisories_of "$at") || { git worktree remove --force "$at"; return 1; }
        git worktree remove --force "$at"
    fi
    new=$(comm -23 <(echo "$found") <(echo "$old"))
    known=$(comm -12 <(echo "$found") <(echo "$old"))
    if [ -n "$known" ]; then
        echo "There before this change, so not failing it (see the issue advisories.yml opened):"
        while read -r line; do echo "${GITHUB_ACTIONS:+::warning::}$line"; done <<< "$known"
    fi
    if [ -n "$new" ]; then
        echo "$new"
        echo "Take the fixed version (cargo update -p <crate>), or, if there is none, name it in deny.toml with why it does not reach Caprice."
        return 1
    fi
}

# The stories API, in the Workers runtime (Miniflare).
api() { (cd web && node --test api/api.test.mjs); }

# Theme programs' host in the browser makes the words the tests' player makes (R36).
host() { (cd web && node --test theme-worker.test.mjs); }

build() {
    local big
    node toolchain/fetch.mjs
    web/build.sh
    echo "the .wasm: $(($(stat -c %s web/dist/*_bg.wasm) / 1048576)) MiB; all of it: $(du -sm web/dist | cut -f1) MiB"
    big=$(find web/dist -type f -size +25599k)
    [ -z "$big" ] || { echo "over Cloudflare's 25 MiB a file: $big"; return 1; }
}

# The build in web/dist, served with the headers readers get. Screenshots go to $SMOKE_OUT.
smoke() {
    local out=${SMOKE_OUT:-target/smoke} server status=0
    mkdir -p "$out"
    node web/serve.mjs 8080 &
    server=$!
    sleep 1
    # Gone already: something else has the port, and would be tested instead.
    kill -0 "$server" 2> /dev/null || { echo "port 8080 is taken: stop what serves there"; return 1; }
    node web/smoke.mjs "$out" || status=$?
    kill "$server"
    return "$status"
}

DESKTOP="tests fixtures clippy dependencies advisories"
BROWSER="api host build smoke"
steps=""
for arg in "${@:-all}"; do
    case $arg in
        all) steps+=" $DESKTOP $BROWSER" ;;
        desktop) steps+=" $DESKTOP" ;;
        browser) steps+=" $BROWSER" ;;
        *) [[ " $DESKTOP $BROWSER " == *" $arg "* ]] || { echo "no check named $arg: $DESKTOP $BROWSER"; exit 2; }
           steps+=" $arg" ;;
    esac
done
# One in a shell of its own, so that a failure anywhere in it ends it (`set -e` is off in a function
# called from a condition). All are made, so that one run says all that is wrong.
failed=""
for step in $steps; do
    if [ "$steps" = " $step" ]; then "$step"; else echo "== $step"; ./check.sh "$step" || failed+=" $step"; fi
done
[ -z "$failed" ] || { echo "failed:$failed"; exit 1; }
[ "$steps" = " ${steps// /}" ] || echo "all passed"
