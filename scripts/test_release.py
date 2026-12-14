"""Verify draft safeguards without network calls, credentials or publication."""

import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import release as r


class DraftTests(unittest.TestCase):
    def setUp(self):
        self.sha = "a" * 40
        values = dict(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_REF="refs/heads/main",
                      GITHUB_REPOSITORY="semnil/live-formant", GITHUB_SHA=self.sha,
                      CREATE_DRAFT="true", REQUESTED_TAG=r.TAG)
        env = patch.dict(os.environ, values, clear=True)
        env.start()
        self.addCleanup(env.stop)
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        for name in [r.WIN, r.MAC]:
            (self.root / name).write_bytes(name.encode())
        r.checksums(self.root)
        self.ci = "success"
        self.tip = self.sha
        self.existing = []
        api = patch.object(r, "api", self.api)
        api.start()
        self.addCleanup(api.stop)

    def api(self, path):
        if path == "commits/main":
            return {"sha": self.tip}
        if path.startswith("actions/"):
            return {"workflow_runs": [{"head_sha": self.sha, "conclusion": self.ci}]}
        if path.startswith("git/"):
            return self.existing
        if path.startswith("releases?"):
            return []
        self.fail(path)

    @patch("release.subprocess.run")
    def test_fail_closed(self, run):
        for field, bad in [("GITHUB_EVENT_NAME", "pull_request"), ("REQUESTED_TAG", "v999"),
                           ("GITHUB_REF", "refs/heads/topic"), ("CREATE_DRAFT", "false")]:
            with patch.dict(os.environ, {field: bad}), self.assertRaises(ValueError):
                r.draft(self.root)
        self.tip = "b" * 40
        with self.assertRaises(ValueError):
            r.draft(self.root)
        self.tip = self.sha
        self.ci = "failure"
        with self.assertRaises(ValueError):
            r.draft(self.root)
        self.ci = "success"
        self.existing = [{"ref": "refs/tags/" + r.TAG}]
        with self.assertRaises(ValueError):
            r.draft(self.root)
        self.existing = []
        (self.root / r.WIN).write_bytes(b"changed")
        with self.assertRaises(ValueError):
            r.draft(self.root)
        run.assert_not_called()

    @patch("release.subprocess.check_output")
    @patch("release.subprocess.run")
    def test_draft_and_remote_hashes(self, run, view):
        import json
        result = dict(isDraft=True, tagName=r.TAG, targetCommitish=self.sha,
                      assets=[{"name": k, "digest": "sha256:" + v}
                              for k, v in r.assets(self.root).items()])
        view.return_value = json.dumps(result)
        r.draft(self.root)
        args = run.call_args.args[0]
        self.assertEqual(args[:7], ["gh", "release", "create", r.TAG,
                                    "--draft", "--target", self.sha])
        result["assets"].pop()
        view.return_value = json.dumps(result)
        with self.assertRaises(ValueError):
            r.draft(self.root)


if __name__ == "__main__":
    unittest.main()
