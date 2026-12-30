"""A deadlock in one branch must not mask an invalid observation in another."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[3]
SKILL = "log-campaign-map"
TRACE = Path("tools/formal-traces") / SKILL


class TraceControlTest(unittest.TestCase):
    def test_reject_one_accepting_branch(self):
        # Run the unmodified CLI below the Cargo workspace so both runs
        # export the real core observations. Only the copied spec changes.
        target = ROOT / "target"
        target.mkdir(exist_ok=True)
        jar = Path(os.environ.get("TLA2TOOLS", target / "formal-checks/tla2tools.jar"))
        with tempfile.TemporaryDirectory(dir=target) as tmp:
            root = Path(tmp)
            for path in (
                ".github/scripts/formal_coverage.toml",
                "tools/check-formal-models.sh",
                "tools/formal-traces/run.sh",
                Path(".agents/skills") / SKILL / "spec/LogCampaignMap.tla",
                TRACE / "LogCampaignMapTrace.cfg",
                TRACE / "mutations.toml",
            ):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / path, root / path)

            path = TRACE / "LogCampaignMapTrace.tla"
            source = (ROOT / path).read_text()
            for old, new in (
                ("VARIABLE delivery", "VARIABLES delivery, branch"),
                ("    /\\ TraceInit\n", r'''    /\ TraceInit
    /\ branch \in IF traceName = "scan_after_cancel" THEN 0..1 ELSE {0}
'''),
                ("DeliveryNext ==\n", "SelectedPath ==\n"),
                ("DeliveryInputs ==", "DeliveryNext == UNCHANGED branch /\\ SelectedPath\n\nDeliveryInputs =="),
                ("e.after = <<reader'.scan, 2,", r'''e.after = <<IF branch = 1 /\ e.arg = "cancel" /\ e.after[1] = "ready"
                         THEN "ready" ELSE reader'.scan, 2,'''),
            ):
                self.assertEqual(source.count(old), 1, old)
                source = source.replace(old, new)
            (root / path).write_text(source)

            def run(*args):
                return subprocess.run(
                    ["bash", "tools/formal-traces/run.sh", *args, SKILL],
                    cwd=root, env=dict(os.environ, TLA2TOOLS=str(jar.resolve())),
                    text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                )

            positive = run()
            self.assertEqual(positive.returncode, 0, positive.stdout[-2000:])
            negative = run("--negative")
            self.assertNotEqual(negative.returncode, 0)
            self.assertIn("Invariant ControlsRejected is violated.", negative.stdout)
            last = negative.stdout.rsplit("\nState ", 1)[-1]
            self.assertIn(r'/\ traceName = "scan_after_cancel"', last)
            self.assertIn(r"/\ traceIndex = 3", last)
            self.assertIn(r"/\ branch = 1", last)


if __name__ == "__main__":
    unittest.main()
