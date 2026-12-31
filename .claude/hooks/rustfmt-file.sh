#!/usr/bin/env bash
# PostToolUse hook (Edit|Write): runs rustfmt on the edited *.rs file so formatting never reaches
# `just verify`. It never blocks: a file that does not parse yet (mid-edit) is left alone.
file=$(jq -r '.tool_input.file_path // empty')
project="${CLAUDE_PROJECT_DIR:-$PWD}"
case "$file" in
    "$project"/*.rs) ;;
    *) exit 0 ;;
esac
[ -f "$file" ] || exit 0
# inside the project dir, so rust-toolchain.toml picks the same compiler as `cargo fmt`
cd "$project" && rustfmt --edition 2024 "$file" >/dev/null 2>&1
exit 0
