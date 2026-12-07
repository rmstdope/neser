"""The ares capture recipe's committed patch and its README stay together (nr-qwhh.16)."""

import unittest
from pathlib import Path

DIR = Path(__file__).parent / "reference_capture"


class TestAresCaptureRecipe(unittest.TestCase):
    def test_readme_names_the_patch_and_the_patch_reads_the_env_vars(self) -> None:
        readme = (DIR / "README.md").read_text(encoding="utf-8")
        patch = (DIR / "ares-capture-frame.patch").read_text(encoding="utf-8")
        self.assertIn("ares-capture-frame.patch", readme)
        for var in ("ARES_CAPTURE_FRAME", "ARES_CAPTURE_OUT"):
            self.assertIn(var, patch)
            self.assertIn(var, readme)

    def test_the_patch_can_keep_ares_hidden_and_the_readme_says_so(self) -> None:
        readme = (DIR / "README.md").read_text(encoding="utf-8")
        patch = (DIR / "ares-capture-frame.patch").read_text(encoding="utf-8")
        self.assertIn('\n+  static const bool hidden = getenv("ARES_CAPTURE_HIDDEN") != nullptr;\n', patch)
        for hidden in ("ARES_CAPTURE_HIDDEN=1", "Video/Driver=None"):
            self.assertIn(hidden, readme)

    def test_a_hidden_ares_fails_instead_of_waiting_on_a_dialog(self) -> None:
        patch = (DIR / "ares-capture-frame.patch").read_text(encoding="utf-8")
        dialog = patch.split("b/hiro/extension/message-dialog.cpp")[-1]
        self.assertIn('\n+  if(getenv("ARES_CAPTURE_HIDDEN")) {\n', dialog)
        self.assertIn("\n+    _exit(1);\n", dialog)

    def test_patch_computes_lod_frac_in_one_cycle_mode(self) -> None:
        """Without it ares draws nothing where one-cycle alpha is scaled by LOD_FRAC (nr-ed14)."""
        patch = (DIR / "ares-capture-frame.patch").read_text(encoding="utf-8")
        self.assertIn("parallel-rdp/parallel-rdp/rdp_renderer.cpp", patch)
        self.assertIn("\n+\t\treturn combiner_accesses_lod_frac(state.combiner[1]);\n", patch)


if __name__ == "__main__":
    unittest.main()
