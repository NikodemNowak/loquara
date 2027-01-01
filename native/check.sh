#!/usr/bin/env bash
# The checks of a pull request. CI runs these same parts.
#
#   native/check.sh                 all that this computer can run
#   native/check.sh code workflows  only these parts
set -euo pipefail
cd "$(dirname "$0")"

skipped=()

# Whether a tool is there. On a computer its check is left out without it, in CI it has to be there.
has() {
    if command -v "$1" > /dev/null; then return; fi
    if [ -n "${CI:-}" ]; then
        echo "$1 is missing"
        exit 1
    fi
    skipped+=("$1: $2")
    return 1
}

code() {
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked
}

dependencies() {
    if has cargo-deny "cargo install --locked cargo-deny"; then cargo deny --locked check; fi
    if has cargo-machete "cargo install --locked cargo-machete"; then cargo machete; fi
}

workflows() {
    # Without advice on style.
    if has actionlint "https://github.com/rhysd/actionlint"; then
        (cd .. && SHELLCHECK_OPTS=--severity=warning actionlint)
    fi
    if has zizmor "cargo install --locked zizmor"; then zizmor --offline --min-severity medium --min-confidence medium ../.github; fi
    if has shellcheck "https://www.shellcheck.net"; then
        shellcheck --severity=warning check.sh packaging/*.sh tests/*.sh
    fi
}

if [ $# = 0 ]; then set -- code dependencies workflows; fi
for part in "$@"; do
    echo "== $part"
    "$part"
done
if [ ${#skipped[@]} -gt 0 ]; then
    echo "Left out, because these are missing:"
    printf '  %s\n' "${skipped[@]}"
fi
