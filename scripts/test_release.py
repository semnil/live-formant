"""Verify draft safeguards without network calls, credentials or publication."""

import json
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
        self.enterContext(patch.dict(os.environ, values, clear=True))
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for name in [r.WIN, r.MAC]:
            (self.root / name).write_bytes(name.encode())
        r.checksums(self.root)
        self.tip = self.sha
        self.tags = []
        self.releases = []
        self.runs = {f"actions/workflows/{name}.yml/runs":
                     [{"head_sha": self.sha, "conclusion": "success"}]
                     for name in ("build", "ownership", "measurements", "packages")}
        self.result = dict(isDraft=True, tagName=r.TAG, targetCommitish=self.sha,
                           assets=[{"name": k, "digest": "sha256:" + v}
                                   for k, v in r.assets(self.root).items()])
        self.enterContext(patch.object(r, "api", self.api))
        self.create = self.enterContext(patch("release.subprocess.run"))
        self.view = self.enterContext(patch("release.subprocess.check_output",
                                            return_value=json.dumps(self.result)))

    def api(self, path):
        if path == "commits/main":
            return {"sha": self.tip}
        if path.startswith("actions/"):
            return {"workflow_runs": self.runs[path.partition("?")[0]]}
        if path.startswith("git/"):
            return self.tags
        if path.startswith("releases?"):
            return self.releases
        self.fail(path)

    def assert_blocked(self, reason):
        self.create.reset_mock()
        self.view.reset_mock()
        with self.assertRaisesRegex(ValueError, reason):
            r.draft(self.root)
        self.create.assert_not_called()
        self.view.assert_not_called()

    def test_dispatch(self):
        for field, bad in [("GITHUB_EVENT_NAME", "pull_request"), ("REQUESTED_TAG", "v999"),
                           ("GITHUB_REF", "refs/heads/topic"),
                           ("GITHUB_REPOSITORY", "other/live-formant")]:
            with self.subTest(field=field), patch.dict(os.environ, {field: bad}):
                self.assert_blocked("Use a manual main run")
        with patch.dict(os.environ, CREATE_DRAFT="false"):
            self.assert_blocked("Draft creation was not requested")

    def test_stale_revision(self):
        self.tip = "b" * 40
        self.assert_blocked("The selected revision is no longer main")

    def test_existing_tag(self):
        self.tags = [{"ref": "refs/tags/" + r.TAG}]
        self.assert_blocked("Tag already exists")

    def test_existing_release_without_tag(self):
        self.releases = [{"tag_name": r.TAG}]
        self.assert_blocked("Release already exists")

    def test_required_runs(self):
        for path in tuple(self.runs):
            for case, runs in [
                ("missing", []),
                ("other revision", [{"head_sha": "b" * 40, "conclusion": "success"}]),
                ("failed", [{"head_sha": self.sha, "conclusion": "failure"}]),
            ]:
                with self.subTest(path=path, case=case), patch.dict(self.runs, {path: runs}):
                    self.assert_blocked("Missing green main run")

    def test_changed_asset(self):
        (self.root / r.WIN).write_bytes(b"changed")
        self.assert_blocked("Release checksums changed")

    def assert_created_and_read(self):
        self.create.assert_called_once()
        self.view.assert_called_once()
        self.assertEqual(self.create.call_args.args[0][:7],
                         ["gh", "release", "create", r.TAG, "--draft", "--target", self.sha])
        self.assertEqual(self.view.call_args.args[0][:4], ["gh", "release", "view", r.TAG])

    def test_draft(self):
        r.draft(self.root)
        self.assert_created_and_read()

    def assert_rejected_result(self, reason, **changes):
        self.view.return_value = json.dumps(self.result | changes)
        with self.assertRaisesRegex(ValueError, reason):
            r.draft(self.root)
        self.assert_created_and_read()

    def test_wrong_draft_target(self):
        self.assert_rejected_result("Unexpected draft target", targetCommitish="b" * 40)

    def test_published_release(self):
        self.assert_rejected_result("Unexpected draft target", isDraft=False)

    def test_wrong_draft_tag(self):
        self.assert_rejected_result("Unexpected draft target", tagName="v999")

    def test_missing_remote_asset(self):
        self.assert_rejected_result("Uploaded assets differ", assets=self.result["assets"][:-1])


if __name__ == "__main__":
    unittest.main()
