import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from check_rebuild import check, snapshot


INFO = "Live Formant.component/Contents/Info.plist"
SIGNATURE = "Live Formant.vst3/Contents/_CodeSignature/CodeResources"
BINARY = "Live Formant.vst3/Contents/MacOS/Live Formant"


class Recovery(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.build = Path(tmp.name)
        self.plugins = self.build / "plugins"
        for name in (INFO, SIGNATURE, BINARY, "Licenses/LICENSE"):
            path = self.plugins / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(name.encode())
        self.original = snapshot(self.plugins)
        self.calls = 0

    def simulate(self, command, *, env):
        self.assertEqual(command, ["cmake", "--build", str(self.build), "--config", "Release",
                                   "--parallel", "2"])
        self.calls += 1
        if self.calls == 1:
            self.assertFalse(self.plugins.exists())
            backup, = self.build.glob("rebuild-*/original")
            shutil.copytree(backup, self.plugins)
            # The second build must compare times with this copy, not the original.
            os.utime(self.plugins / BINARY, (1600000000, 1600000000))
            self.restored = snapshot(self.plugins)
        elif self.calls == 2:
            self.assertEqual(snapshot(self.plugins), self.restored)
        else:
            current = snapshot(self.plugins)
            changed = {name for name in current if current[name] != self.restored[name]}
            self.assertEqual(changed, {INFO, SIGNATURE})
            for name in changed:
                self.assertNotEqual(current[name].sha256, self.original[name].sha256)
                self.assertLess(current[name].mtime_ns, self.original[name].mtime_ns)
                (self.plugins / name).write_bytes(name.encode())
        return subprocess.CompletedProcess(command, 0)

    def test_package_uses_rebuilt_files(self):
        for mac in (False, True):
            with self.subTest(mac=mac), patch("check_rebuild.run", side_effect=self.simulate):
                self.calls = 0
                check(self.build, mac)
                self.assertEqual(self.calls, 3 if mac else 2)
                self.assertEqual(snapshot(self.plugins)[BINARY], self.restored[BINARY])
                self.assertEqual(list(self.build.iterdir()), [self.plugins])

    def test_failed_build_restores_original_directory(self):
        with patch("check_rebuild.run", return_value=subprocess.CompletedProcess([], 1)):
            with self.assertRaisesRegex(ValueError, "cmake exited with status 1"):
                check(self.build, False)
        self.assertEqual(snapshot(self.plugins), self.original)

    def test_missing_extra_and_wrong_hash(self):
        def broken(*args, **kwargs):
            result = self.simulate(*args, **kwargs)
            (self.plugins / INFO).unlink()
            (self.plugins / SIGNATURE).write_bytes(b"wrong")
            (self.plugins / "extra").touch()
            return result

        with patch("check_rebuild.run", side_effect=broken), self.assertRaises(ValueError) as error:
            check(self.build, True)
        for message in (f"{INFO}: missing", f"{SIGNATURE}: content changed", "extra: unexpected"):
            self.assertIn(message, str(error.exception))
        self.assertEqual(snapshot(self.plugins), self.original)

    def test_unchanged_build_rejects_touch(self):
        def touch(*args, **kwargs):
            result = self.simulate(*args, **kwargs)
            if self.calls == 2:
                os.utime(self.plugins / BINARY, (1700000000, 1700000000))
            return result

        with patch("check_rebuild.run", side_effect=touch):
            with self.assertRaisesRegex(ValueError, f"{BINARY}: modification time changed"):
                check(self.build, False)

    @unittest.skipUnless(os.name == "posix", "macOS signing command")
    def test_unchanged_build_rejects_signing_even_if_ignored(self):
        def sign(*args, **kwargs):
            result = self.simulate(*args, **kwargs)
            if self.calls == 2:
                env = kwargs["env"]
                self.assertIn("LF_SIGN_LOG", env)
                subprocess.run(["codesign", "--version"], env=env)
            return result

        with patch("check_rebuild.run", side_effect=sign):
            with self.assertRaisesRegex(ValueError, "Unexpected codesign.*--version"):
                check(self.build, True)

    def test_touching_stale_metadata_does_not_restore_it(self):
        def touch(*args, **kwargs):
            if self.calls < 2:
                return self.simulate(*args, **kwargs)
            for name in (INFO, SIGNATURE):
                (self.plugins / name).touch()
            return subprocess.CompletedProcess(args[0], 0)

        with patch("check_rebuild.run", side_effect=touch), self.assertRaises(ValueError) as error:
            check(self.build, True)
        for name in (INFO, SIGNATURE):
            self.assertIn(f"{name}: content changed", str(error.exception))
        self.assertEqual(snapshot(self.plugins), self.original)


if __name__ == "__main__":
    unittest.main()
