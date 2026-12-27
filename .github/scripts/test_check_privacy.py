import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
CHECK = Path(".github/scripts/check_privacy.py")
GIT = ("git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false")
SAMPLE = "2030/01/02 03:04:05 123 abcd [INFO Client 1] @From Synthetic: PRIVATE_TEXT"
RAW = SAMPLE.replace("Client 1", "Client 4321")


class PrivacyTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        self.git("init", "-q")
        self.git("config", "core.hooksPath", str(ROOT / ".githooks"))
        (self.repo / CHECK).parent.mkdir(parents=True)
        shutil.copyfile(ROOT / CHECK, self.repo / CHECK)

    def run_cmd(self, *args):
        env = os.environ.copy()
        env["PATH"] = str(Path(sys.executable).parent) + os.pathsep + env["PATH"]
        return subprocess.run(args, cwd=self.repo, env=env, capture_output=True)

    def git(self, *args):
        result = self.run_cmd(*GIT, *args)
        result.check_returncode()
        return result.stdout.strip().decode()

    def stage(self, text):
        file = self.repo / "test data.rs"
        file.write_text(text + "\n", encoding="utf-8")
        self.git("add", "--", file.name)
        return file

    def test_hook_checks_index_and_does_not_echo_content(self):
        file = self.stage("ok\nconst LOG = " + RAW)
        file.write_text(SAMPLE, encoding="utf-8")
        result = self.run_cmd(*GIT, "commit", "-qm", "unsafe sample")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"test data.rs:2", result.stderr)
        self.assertNotIn(b"PRIVATE_TEXT", result.stderr)
        self.stage(SAMPLE).write_text(RAW, encoding="utf-8")
        self.git("commit", "-qm", "synthetic sample")

    def test_ci_catches_log_even_if_removed_in_next_commit(self):
        self.stage(SAMPLE)
        self.git("commit", "-qm", "base")
        base = self.git("rev-parse", "HEAD")
        self.stage(RAW)
        self.git("commit", "-qnm", "bypassed hook")
        self.stage("clean")
        self.git("commit", "-qm", "remove log")
        result = self.run_cmd(sys.executable, str(CHECK), "--base", base)
        self.assertEqual(result.returncode, 1)
        self.assertIn(b"test data.rs:1", result.stderr)
        self.assertNotIn(b"PRIVATE_TEXT", result.stderr)

    def test_ci_allows_cleanup_and_synthetic_logs(self):
        self.stage(RAW)
        self.git("commit", "-qnm", "old sample")
        base = self.git("rev-parse", "HEAD")
        self.stage(SAMPLE + "\nPOESESSID=<REDACTED>")
        self.git("commit", "-qm", "replace old sample")
        self.run_cmd(sys.executable, str(CHECK), "--base", base).check_returncode()
        self.assertNotEqual(self.run_cmd(sys.executable, str(CHECK), "--base", "").returncode, 0)

    def test_forced_binary_game_log_is_blocked(self):
        file = self.repo / "kakaoclient-copy.TXT"
        file.write_bytes(b"\0PRIVATE_TEXT")
        self.git("add", "-f", file.name)
        result = self.run_cmd(sys.executable, str(CHECK), "--staged")
        self.assertEqual(result.returncode, 1)
        self.assertNotIn(b"PRIVATE_TEXT", result.stderr)

    def test_session_cookie_in_added_line(self):
        token = "fake" * 8
        self.stage('{"POESESSID": "' + token + '"}')
        result = self.run_cmd(sys.executable, str(CHECK), "--staged")
        self.assertEqual(result.returncode, 1)
        self.assertIn(b"POESESSID", result.stderr)
        self.assertNotIn(token.encode(), result.stderr)
