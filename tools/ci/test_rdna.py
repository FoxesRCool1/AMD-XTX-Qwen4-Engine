"""Negative checks for the CPU-only compiler job. No Vulkan loader needed."""

import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import rdna


class OfflineTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_refuse_visible_devices(self):
        with (
            patch("rdna.os.path.lexists", return_value=True),
            self.assertRaisesRegex(RuntimeError, "/dev/dri"),
        ):
            rdna.shim_environment(self.root, "navi31")

    @patch("rdna.sys.platform", "linux")
    @patch("rdna.os.path.lexists", return_value=False)
    def test_missing_shim_or_profile(self, _exists):
        (self.root / "radv.json").touch()
        with self.assertRaises(FileNotFoundError):
            rdna.shim_environment(self.root, "navi31")
        lib = self.root / "lib"
        lib.mkdir()
        (lib / "libamdgpu_noop_drm_shim.so").touch()
        (lib / "libvulkan_radeon.so").touch()
        with patch("rdna.subprocess.check_output", return_value="navi31\nnavi33\n"):
            with self.assertRaisesRegex(RuntimeError, "lacks navi32"):
                rdna.shim_environment(self.root, "navi32")
            env = rdna.shim_environment(self.root, "navi33")
        self.assertEqual(env["AMDGPU_GPU_ID"], "navi33")
        self.assertEqual(env["LD_LIBRARY_PATH"], str(lib))

    def test_wrong_chip_on_later_pipeline(self):
        stats = (
            "(RADV NAVI31)\nVGPRs: 32\nSpilled VGPRs: 0\n"
            "Spilled SGPRs: 0\nScratch size: 0\nLDS size: 0\n"
        )
        cases = {("a", 32): {"a"}, ("b", 64): {"b"}}
        with (
            patch.object(rdna.flight, "variants", return_value=cases),
            patch("rdna.subprocess.check_output", side_effect=[stats, "(RADV NAVI33)"]),
            self.assertRaisesRegex(RuntimeError, "expected navi31 for b"),
        ):
            rdna.flight.screen(self.root, self.root / "test.tsv", shim={})
