"""Offline checks for the combined release kit. No model or real session data."""
import csv
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile


class ReleaseKit(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(temp.cleanup)
        cls.root = Path(temp.name)
        cls.kit = cls.root / "kit"
        subprocess.run([sys.executable, str(Path(__file__).with_name("build.py")), str(cls.kit)],
                       check=True)

    def test_kit(self):
        ids = [f"S{i:02}" for i in range(1, 17)] + [f"W{i:02}" for i in range(1, 7)]
        html = (self.kit / "index.html").read_text(encoding="utf-8")
        cases = json.loads(re.search(r"const cases = (.*);", html)[1])
        self.assertEqual([title[:3] for title, _, _ in cases], ids)
        with (self.kit / "results.csv").open(encoding="utf-8-sig", newline="") as f:
            self.assertEqual([r[1] for r in list(csv.reader(f))[1:]], ids)
        with ZipFile(self.kit / "atlas-search-v4.zip") as package:
            self.assertIsNone(package.testzip())
            for name in ("CASES.md", "index.html", "results.csv", "check.py", "manifest.json"):
                self.assertEqual(package.read("atlas-search-v4/" + name), (self.kit / name).read_bytes())

    def audit(self, files, *args, ok=True):
        path = self.root / "session.zip"
        with ZipFile(path, "w") as archive:
            for name, rows in files.items():
                archive.writestr(name, "\n".join(json.dumps(row) for row in rows))
        result = subprocess.run([sys.executable, str(self.kit / "check.py"), str(path), *args],
                                capture_output=True)
        self.assertEqual(result.returncode == 0, ok, result.stdout + result.stderr)
        if not ok:
            self.assertIn(b"FAIL:", result.stderr)

    def test_wait(self):
        start = dict(timestampMs=100000, durationMs=2000, turns=1, toolCalls=1, errors=0,
                     toolFailures=0, tokensUsed=32, changed=True, distinctTools=["bash"])
        idle = dict(start, timestampMs=164000, durationMs=66000, changed=False)
        name = "agent/subagents/a/progress.jsonl"
        self.audit({name: [start, idle]}, "--wait")
        self.audit({}, "--wait", ok=False)
        for bad in (dict(idle, prompt="private"), dict(idle, toolCalls=2),
                    dict(idle, durationMs=3000), dict(idle, distinctTools=["bash -c example"])):
            self.audit({name: [start, bad]}, "--wait", ok=False)
        multi = {name: [start, idle], "agent/subagents/b/progress.jsonl": []}
        self.audit(multi, "--wait", ok=False)
        self.audit(multi, "--wait", "--child", "a")
        self.audit(multi, "--wait", "--child", "missing", ok=False)

    def test_grep(self):
        opened = dict(sessionUpdate="tool_call", toolCallId="t", title="grep",
                      rawInput={"pattern": "querySphStoreInfo"})
        for code in (0, 1, -1):
            done = dict(toolCallId="t", status="completed", rawOutput={"type": "GrepSearch",
                                                                    "exit_code": code})
            self.audit({"agent/updates.jsonl": [{"params": {"update": u}} for u in (opened, done)]},
                       ok=code != -1)


if __name__ == "__main__":
    unittest.main()
