import importlib.util
import json
import pathlib
import unittest


def load(name):
    path = pathlib.Path(__file__).with_name(name)
    spec = importlib.util.spec_from_file_location(name.replace("-", "_").removesuffix(".py"), path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


bash = load("guard-bash.py")
secrets = load("guard-secrets.py")


class GuardBashTests(unittest.TestCase):
    def blocked(self, command):
        self.assertIsNotNone(bash.violation(command), command)

    def allowed(self, command):
        self.assertIsNone(bash.violation(command), command)

    def test_git_history_changes_are_blocked(self):
        for c in [
            "git commit -m x", "git push origin main", "git -C . commit -am x", "git reset --hard HEAD~1",
            "git clean -fd", "git checkout -- .", "git rebase main", "git stash",
            "echo ok && git push", "bash -c 'git commit -m x'", "sudo git push", "FOO=1 git commit",
            "/usr/bin/git push",
        ]:
            self.blocked(c)

    def test_read_only_git_is_allowed(self):
        for c in ["git status", "git diff --stat", "git log --oneline -5", "git show HEAD", "git blame src/main.rs"]:
            self.allowed(c)

    def test_dangerous_just_recipes_are_blocked(self):
        for c in ["just db-reset", "just deploy", "just --justfile x db-wipe", "just FOO=1 rollback"]:
            self.blocked(c)

    def test_server_and_role_recipes_are_blocked(self):
        for c in ["just ship-restart", "just ship-up", "just db-app-role", "just FOO=1 ship-up", "just ssh", "just docker-upgrade", "just env-init-prod",
                  "just generate-production-environment-file", "U8VIEWS_SITE_HOST=x just generate-production-environment-file"]:
            self.blocked(c)

    def test_every_ansible_module_recipe_is_blocked(self):
        for c in ["just ansible::ship", "just ansible::bootstrap", "just ansible::provision-check", "just ansible ping", "bash -c 'just ansible::ship'"]:
            self.blocked(c)

    def test_normal_just_recipes_are_allowed(self):
        for c in ["just verify", "just test", "just db-up", "just fmt", "just env-up", "just status", "just restart-all", "just ship-build", "just migrate-up", "just db-seed"]:
            self.allowed(c)

    def test_heredoc_body_is_not_a_command(self):
        self.allowed("cat > CLAUDE.md <<'E'\nnever run git commit\nE\necho done")
        self.blocked("cat <<'E' > x\nhi\nE\ngit commit -m x")

    def test_quoted_text_is_not_a_command(self):
        self.allowed('echo "run git commit later"')


class GuardSecretsTests(unittest.TestCase):
    def test_secret_paths(self):
        for p in [".env", "./.env", ".env.production", ".production.env", "./.production.env", "deploy/.production.env", "secrets/key.txt", "a/b/id_rsa", "app.pem", "x/../.env"]:
            self.assertIsNotNone(secrets.violation("Read", {"file_path": p}), p)

    def test_normal_paths(self):
        for p in ["env.example", "src/main.rs", "docs/decisions.md", "Cargo.toml", ".github/workflows/ci.yml"]:
            self.assertIsNone(secrets.violation("Read", {"file_path": p}), p)

    def test_secrets_are_not_changed_either(self):
        for tool in ["Edit", "Write"]:
            for p in [".env", ".production.env", "secrets/app.txt", "certs/site.pem", "site.key"]:
                self.assertIsNotNone(secrets.violation(tool, {"file_path": p}), (tool, p))
            self.assertIsNone(secrets.violation(tool, {"file_path": "src/main.rs"}), tool)
        self.assertIsNotNone(secrets.violation("NotebookEdit", {"notebook_path": "secrets/a.ipynb"}))

    def test_the_hook_runs_for_every_tool_it_knows(self):
        settings = json.loads(pathlib.Path(__file__).parent.with_name("settings.json").read_text())
        [matcher] = [
            entry["matcher"]
            for entry in settings["hooks"]["PreToolUse"]
            if "guard-secrets.py" in entry["hooks"][0]["command"]
        ]
        self.assertEqual(set(matcher.split("|")), {"Read", "Edit", "Write", "NotebookEdit", "Grep", "Glob", "Bash"})

    def test_bash_arguments(self):
        self.assertIsNotNone(secrets.violation("Bash", {"command": "cat .env"}))
        self.assertIsNotNone(secrets.violation("Bash", {"command": "cat .production.env"}))
        self.assertIsNotNone(secrets.violation("Bash", {"command": "cp .production.env /tmp/x"}))
        self.assertIsNotNone(secrets.violation("Bash", {"command": "grep KEY secrets/prod.txt"}))
        self.assertIsNone(secrets.violation("Bash", {"command": "cat env.example"}))

    def test_heredoc_body_is_not_an_access(self):
        command = "cat > .gitignore <<'E'\n.env\nsecrets\nE\necho done"
        self.assertIsNone(secrets.violation("Bash", {"command": command}))
        self.assertIsNotNone(secrets.violation("Bash", {"command": "cat <<'E' > x\nhi\nE\ncat .env"}))

    def test_grep_and_glob(self):
        self.assertIsNotNone(secrets.violation("Grep", {"path": ".env", "pattern": "x"}))
        self.assertIsNotNone(secrets.violation("Glob", {"pattern": ".env"}))
        self.assertIsNone(secrets.violation("Grep", {"path": "src", "pattern": "env"}))


if __name__ == "__main__":
    unittest.main()
