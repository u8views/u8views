"""Tests of the scripts that stand between the owner and a wrong deploy or a lost database: `just scripts-test`."""

import re
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
ROOT = SCRIPTS.parent
COMPLETE = "SELECT 1;\n--\n-- PostgreSQL database dump complete\n--\n\n\\unrestrict abc\n\n"


def run(script, *args):
    return subprocess.run([str(SCRIPTS / script), *map(str, args)], capture_output=True, text=True)


class Scratch(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.dir = Path(scratch.name)

    def put(self, name, content=""):
        (self.dir / name).write_text(content)


class ShipTarget(Scratch):
    def check(self, target):
        return run("just/ship-target.sh", self.dir, target)

    def assert_allowed(self, target):
        result = self.check(target)
        self.assertEqual(result.returncode, 0, result.stderr)

    def assert_refused(self, target, reason):
        result = self.check(target)
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn(reason, result.stderr)

    def test_the_target_must_be_the_one_of_the_server(self):
        self.put(".shipped")
        for value, server, other in [
            ("staging.u8views.com", "staging", "production"),
            ('"staging.u8views.com"  # test server', "staging", "production"),
            ("u8views.com", "production", "staging"),
            ("", "production", "staging"),
        ]:
            with self.subTest(value=value):
                self.put(".env", f"ENVIRONMENT=production\nSITE_HOST={value}\nRUST_LOG=info\n")
                self.assert_allowed(server)
                self.assert_refused(other, f"this is the {server} server")

    def test_a_server_without_the_variable_is_production(self):
        self.put(".shipped")
        self.put(".env", "ENVIRONMENT=production\n")
        self.assert_allowed("production")
        self.assert_refused("staging", "this is the production server")

    def test_the_first_deploy_goes_into_an_empty_directory(self):
        self.assert_allowed("production")
        self.assert_allowed("staging")
        self.put(".env", "SITE_HOST=staging.u8views.com\n")
        self.put(".production.env")
        self.assert_allowed("staging")
        self.assert_refused("production", "this is the staging server")

    def test_a_directory_of_something_else_is_left_alone(self):
        self.put("docker-compose.yml")
        self.assert_refused("production", "files that just ship did not put there")

    def test_a_server_that_was_not_prepared_is_refused(self):
        self.dir = self.dir / "missing"
        self.assert_refused("production", "provision")

    def test_an_unknown_target_is_refused_and_no_other_value_is_printed(self):
        self.assert_refused("prod", "production or staging is expected")
        self.put(".env", "POSTGRES_PASSWORD=do-not-print\nSITE_HOST=u8views.com\n")
        for target in ("production", "staging"):
            result = self.check(target)
            self.assertNotIn("do-not-print", result.stdout + result.stderr)


class ShipFromACommit(unittest.TestCase):
    def test_new_files_make_the_tree_dirty_too(self):
        """`ship-build` copies migrations/ as it is: a migration that was never committed must stop it."""
        recipe = re.search(r"^ship-build:.*\n((?:[ \t].*\n|\n)+)", (ROOT / "justfile").read_text(), re.MULTILINE).group(1)
        checks = re.findall(r"git status [^)&>\n]*", recipe)
        self.assertEqual(len(checks), 3, checks)
        for check in checks:
            with self.subTest(check=check):
                self.assertIn("--untracked-files=all", check)


class CargoCredentials(unittest.TestCase):
    """Cargo runs code of the dependencies: no command of it may see the credentials of the container."""

    justfile = (ROOT / "justfile").read_text()

    def variable(self, name):
        return re.search(rf'^{name} := (.*)$', self.justfile, re.MULTILINE).group(1)

    def test_every_secret_of_the_container_is_unset(self):
        compose = (ROOT / "docker-compose.yml").read_text()
        secrets = set(re.findall(r"^ +(\w*(?:SECRET|TOKEN|GITHUB\w*KEY)\w*):", compose, re.MULTILINE))
        self.assertIn("GITHUB_CLIENT_SECRET", secrets)
        prepare = (SCRIPTS / "sqlx-prepare.sh").read_text()
        unset = re.search(r"unset ([A-Z_ ]+)", prepare).group(1).split()
        for name in secrets:
            self.assertIn(f"-u {name}", self.variable("scrub_github"))
            self.assertIn(name, unset)
        self.assertTrue(self.variable("scrub").startswith("scrub_github + "))

    def test_every_cargo_command_runs_without_them(self):
        commands = [
            line
            for line in self.justfile.splitlines()
            if re.search(r"\bcargo (build|check|clippy|fmt|test|deny|update|run|sqlx)\b", line)
            and re.search(r"\bapp\b", line)
            and not line.lstrip().startswith("#")
        ]
        self.assertGreater(len(commands), 8)
        for line in commands:
            with self.subTest(line=line):
                self.assertRegex(line, r"\bscrub(_github)?\b")


def contrast(one, other):
    """The contrast ratio of two #rrggbb colors (WCAG 2)."""

    def luminance(color):
        channels = [int(color[i : i + 2], 16) / 255 for i in (1, 3, 5)]
        linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in channels]
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]

    dark, light = sorted([luminance(one), luminance(other)])
    return (light + 0.05) / (dark + 0.05)


class Contrast(unittest.TestCase):
    def test_text_is_readable_in_both_themes(self):
        """docs/design-system.md, principle 4: at least 4.5:1 (WCAG AA) for text."""
        css = (ROOT / "frontend/css/themes.css").read_text()
        light = dict(re.findall(r"(--color-[\w-]+): (#[0-9a-f]{6});", css.split("@media", 1)[0]))
        dark = light | dict(re.findall(r"(--color-[\w-]+): (#[0-9a-f]{6});", css.split("@media", 1)[1]))
        for name, theme in [("light", light), ("dark", dark)]:
            for text in ["text", "text-muted", "text-subtle"]:
                for background in ["bg-page", "bg-surface", "bg-inset", "bg-hover"]:
                    with self.subTest(theme=name, text=text, background=background):
                        ratio = contrast(theme[f"--color-{text}"], theme[f"--color-{background}"])
                        self.assertGreaterEqual(ratio, 4.5)

    def test_the_number_of_a_counter_is_readable_and_its_blue_is_the_same_everywhere(self):
        css = (ROOT / "frontend/css/themes.css").read_text()
        colors = dict(re.findall(r"(--color-counter-[\w-]+): (#[0-9a-f]{6});", css))
        value = colors["--color-counter-value-bg"]
        self.assertGreaterEqual(contrast(colors["--color-counter-label-text"], value), 4.5)
        logo = "frontend/images/brand/logo-wordmark.svg"
        for source in ["src/badge.rs", "templates/badge/all.svg", "templates/badge/single.svg", logo]:
            with self.subTest(source=source):
                self.assertIn(f'"{value.upper()}"', (ROOT / source).read_text())
        channels = tuple(int(value[i : i + 2], 16) for i in (1, 3, 5))
        self.assertIn(str(channels), (SCRIPTS / "og-image.py").read_text())


class Restore(Scratch):
    def test_a_complete_dump_is_one_transaction(self):
        self.put("dump.sql", COMPLETE)
        result = run("db/restore.sh", self.dir / "dump.sql")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(result.stdout.startswith("BEGIN;\n"))
        self.assertTrue(result.stdout.endswith("\nCOMMIT;\n"))
        self.assertIn(COMPLETE, result.stdout)
        checked = run("db/restore.sh", "--check", self.dir / "dump.sql")
        self.assertEqual((checked.returncode, checked.stdout), (0, ""))

    def test_nothing_is_printed_for_a_dump_that_is_cut_off_or_missing(self):
        self.put("cut.sql", COMPLETE[:20])
        self.put("empty.sql")
        for name in ("cut.sql", "empty.sql", "missing.sql"):
            for args in ([], ["--check"]):
                with self.subTest(name=name, args=args):
                    result = run("db/restore.sh", *args, self.dir / name)
                    self.assertEqual((result.returncode, result.stdout), (1, ""))


if __name__ == "__main__":
    unittest.main()
