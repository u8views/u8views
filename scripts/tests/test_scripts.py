"""Tests of the scripts that stand between the owner and a wrong deploy or a lost database: `just scripts-test`."""

import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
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
