#!/usr/bin/env python3
"""PreToolUse hook for Read|Edit|Write|NotebookEdit|Grep|Glob|Bash: blocks reading and changing files that hold secrets.

Secret-looking paths: `.env`, `.env.*` and `.production.env` (made by `just generate-production-environment-file`), anything under `secrets/`, private keys (`*.pem`, `*.key`,
`id_rsa*`, `id_ed25519*`), GitHub App key files, `.netrc`, `.pgpass`. `env.example` is allowed.

Like guard-bash.py it is a guard against accidents, not a security boundary. Exit code 2 blocks the call.
"""
import fnmatch
import json
import os
import re
import shlex
import sys

BLOCKED_NAMES = [
    ".env", ".env.*", ".production.env", "*.pem", "*.key", "id_rsa*", "id_ed25519*", "id_ecdsa*", ".netrc", ".pgpass",
    "*private-key*", "*.p12", "*.pfx",
]
ALLOWED_NAMES = {"env.example", ".env.example"}
BLOCKED_DIRS = {"secrets", ".secrets", "secrets-backup", "secrets-restore", ".ssh", ".gnupg"}


def is_secret_path(path):
    if not path:
        return False
    parts = [p for p in path.replace("\\", "/").split("/") if p]
    if not parts:
        return False
    if any(p in BLOCKED_DIRS for p in parts[:-1]) or parts[-1] in BLOCKED_DIRS:
        return True
    name = parts[-1]
    if name in ALLOWED_NAMES:
        return False
    return any(fnmatch.fnmatch(name, pattern) for pattern in BLOCKED_NAMES)


def strip_heredocs(command):
    """Removes heredoc bodies: text written into a file is not an access to a secret."""
    lines, out, terminator = command.split("\n"), [], None
    for line in lines:
        if terminator is not None:
            if line.strip() == terminator:
                terminator = None
            continue
        out.append(line)
        match = re.search(r"<<-?\s*['\"]?(\w+)['\"]?", line)
        if match:
            terminator = match.group(1)
    return "\n".join(out)


def candidate_paths(tool, tool_input):
    if tool in ("Read", "Edit", "Write"):
        yield tool_input.get("file_path", "")
    elif tool == "NotebookEdit":
        yield tool_input.get("notebook_path", "")
    elif tool in ("Grep", "Glob"):
        yield tool_input.get("path", "") or ""
        yield tool_input.get("glob", "") or ""
        yield tool_input.get("pattern", "") if tool == "Glob" else ""
    elif tool == "Bash":
        command = strip_heredocs(tool_input.get("command", ""))
        try:
            tokens = shlex.split(command, posix=True)
        except ValueError:
            tokens = command.split()
        for token in tokens:
            # `--file=.env`, `<.env` style arguments
            yield token.split("=", 1)[-1].lstrip("<>")


def violation(tool, tool_input):
    for path in candidate_paths(tool, tool_input):
        if is_secret_path(os.path.normpath(path) if path else path):
            return (
                f"Access to `{path}` is blocked: it looks like a secret (CLAUDE.md, \"Secrets\"). "
                "Use `env.example` for variable names; ask the owner for anything else."
            )
    return None


def main():
    try:
        data = json.load(sys.stdin)
    except json.JSONDecodeError:
        return 0
    message = violation(data.get("tool_name", ""), data.get("tool_input") or {})
    if message:
        print(message, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
