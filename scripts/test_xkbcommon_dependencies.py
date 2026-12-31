"""Only the reviewed Xkbcommon source is built."""

from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_xkbcommon as producer
from dependency_archive import digest


class XkbcommonDependencyTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.bytes = b"reviewed source bytes"
        self.source = {"url": "https://example.invalid/source.tar.xz",
                       "size": len(self.bytes), "sha256": digest(self.bytes)}

    def test_sandbox_source_bytes_still_require_the_reviewed_identity(self):
        source = self.root / "source.tar"
        source.write_bytes(self.bytes)
        producer.verify_source(source, self.source)
        for data in (self.bytes[:-1], self.bytes + b"x", b"x" * len(self.bytes)):
            source.write_bytes(data)
            with self.assertRaisesRegex(ValueError, "reviewed recipe"):
                producer.verify_source(source, self.source)



if __name__ == "__main__":
    unittest.main()
