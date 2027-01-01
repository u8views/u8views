#!/usr/bin/env python3
"""PreToolUse hook for Bash: blocks commands that this project reserves for the owner.

- git commit / push and other commands that create or rewrite history: the owner commits (CLAUDE.md, "Git").
- just recipes that wipe data or touch servers.

It is a guard against accidents, not a security boundary: the command is split into simple commands
and checked token by token (also inside `bash -c "..."`), so exotic quoting can slip past.
Exit code 2 blocks the call and shows the message to the model.
"""
import json
import re
import shlex
import sys

GIT_BLOCKED = {
    "commit", "push", "cherry-pick", "revert", "am", "rebase", "merge", "reset", "clean",
    "restore", "checkout", "switch", "stash", "gc", "filter-branch",
}
GIT_OPTIONS_WITH_ARG = {"-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path"}

JUST_BLOCKED = {
    # data: wipe or replace a database
    "db-reset", "db-wipe", "db-restore",
    # deploy and servers
    "deploy", "rollback", "ship", "provision",
    "ship-restart", "ship-up",
    # a shell on the server, a server-wide Docker upgrade, the production secrets file
    "ssh", "docker-upgrade", "env-init-prod", "generate-production-environment-file",
    # creates a database role with a password
    "db-app-role",
}
# just modules: every recipe of the module is closed (`just ansible::ship`, `just ansible bootstrap`)
JUST_BLOCKED_MODULES = {"ansible"}
JUST_OPTIONS_WITH_ARG = {"-f", "--justfile", "-d", "--working-directory", "--set", "--dotenv-path"}

WRAPPERS = {"sudo", "env", "time", "nohup", "command", "exec", "nice", "xargs"}
OPERATORS = set(";&|()\n`")


def strip_heredocs(command):
    """Removes heredoc bodies: text written into a file is not a command."""
    out, terminator = [], None
    for line in command.split("\n"):
        if terminator is not None:
            if line.strip() == terminator:
                terminator = None
            continue
        out.append(line)
        match = re.search(r"<<-?\s*['\"]?(\w+)['\"]?", line)
        if match:
            terminator = match.group(1)
    return "\n".join(out)


def split_commands(command):
    """Yields the simple commands of a shell line as token lists, honouring quotes."""
    command = strip_heredocs(command)
    lexer = shlex.shlex(command, posix=True, punctuation_chars="".join(OPERATORS))
    lexer.whitespace = " \t\r"
    lexer.whitespace_split = True
    current = []
    try:
        for token in lexer:
            if token and set(token) <= OPERATORS:
                if current:
                    yield current
                current = []
            else:
                current.append(token)
    except ValueError:  # unbalanced quotes: check what was read so far
        pass
    if current:
        yield current


def strip_prefix(tokens):
    """Drops `VAR=value` assignments and wrappers (sudo, env, time...) in front of the command."""
    i = 0
    while i < len(tokens):
        t = tokens[i]
        if re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", t) or t in WRAPPERS or (t.startswith("-") and i > 0):
            i += 1
        else:
            break
    return tokens[i:]


def first_positional(tokens, options_with_arg):
    i = 0
    while i < len(tokens):
        t = tokens[i]
        if t in options_with_arg:
            i += 2
        elif t.startswith("-"):
            i += 1
        elif "=" in t and t.split("=", 1)[0].isidentifier():  # just: `name=value` override
            i += 1
        else:
            return t
    return None


def violation(command, depth=0):
    for tokens in split_commands(command):
        tokens = strip_prefix(tokens)
        if not tokens:
            continue
        program = tokens[0].rsplit("/", 1)[-1]
        if program in ("bash", "sh", "zsh") and "-c" in tokens and depth < 3:
            index = tokens.index("-c")
            if index + 1 < len(tokens):
                inner = violation(tokens[index + 1], depth + 1)
                if inner:
                    return inner
        elif program == "git":
            sub = first_positional(tokens[1:], GIT_OPTIONS_WITH_ARG)
            if sub in GIT_BLOCKED:
                return (
                    f"`git {sub}` is blocked by the project rules: only the owner changes git history and "
                    "the working-tree state of branches (CLAUDE.md, \"Git\"). Prepare the changes in the "
                    "working tree and tell the owner they can be committed."
                )
        elif program == "just":
            recipe = first_positional(tokens[1:], JUST_OPTIONS_WITH_ARG)
            if recipe in JUST_BLOCKED or (recipe or "").split("::")[0] in JUST_BLOCKED_MODULES:
                return (
                    f"`just {recipe}` changes data or servers and is closed to Claude Code. "
                    "Ask the owner to run it (`! just ...` in this session)."
                )
    return None


def main():
    try:
        data = json.load(sys.stdin)
    except json.JSONDecodeError:
        return 0
    command = (data.get("tool_input") or {}).get("command") or ""
    message = violation(command)
    if message:
        print(message, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
