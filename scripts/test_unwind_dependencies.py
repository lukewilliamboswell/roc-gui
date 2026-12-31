"""An existing unwind candidate is never replaced."""

from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_unwind


class UnwindDependencyTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
    def test_existing_candidate_is_not_rebuilt_or_overwritten(self):
        candidate = self.root / "unwind-x64glibc.tar"
        candidate.write_bytes(b"original tested bytes")
        with patch.object(build_unwind.nix_link_inputs.subprocess, "check_output") as download:
            with self.assertRaises(FileExistsError):
                build_unwind.build(self.root)
        download.assert_not_called()
        self.assertEqual(candidate.read_bytes(), b"original tested bytes")



if __name__ == "__main__":
    unittest.main()
