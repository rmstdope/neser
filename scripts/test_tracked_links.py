"""Every link git tracks under web/roms resolves in a fresh clone.

web/roms/manual_tests pointed for months at a folder git held nothing in, so it was broken in
every clone and worktree, and tools that resolve links refused the whole web tree (nr-5idt).
The target must hold tracked files: a file that only this machine has does not count.
"""

import posixpath
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).parents[1]
SERVED_ROMS = "web/roms"
SYMLINK_MODE = "120000"


def git(*args: str) -> str:
    return subprocess.run(["git", "-C", str(ROOT), *args], check=True, capture_output=True, text=True).stdout


def tracked_links(folder: str) -> dict[str, str]:
    """Path -> link text, as committed or staged, for every link tracked under `folder`."""
    links = {}
    for line in git("ls-files", "-s", "--", folder).splitlines():
        info, path = line.split("\t", 1)
        mode, blob, _stage = info.split()
        if mode == SYMLINK_MODE:
            links[path] = git("cat-file", "blob", blob)
    return links


class TrackedLinksTest(unittest.TestCase):
    def test_every_served_rom_link_points_at_tracked_files(self) -> None:
        links = tracked_links(SERVED_ROMS)
        self.assertTrue(links, f"no tracked link found under {SERVED_ROMS}")
        for path, text in links.items():
            with self.subTest(link=path):
                target = posixpath.normpath(posixpath.join(posixpath.dirname(path), text))
                self.assertTrue(
                    git("ls-files", "--", f":(literal){target}"),
                    f"{path} -> {text}: git tracks nothing at {target}",
                )


if __name__ == "__main__":
    unittest.main()
