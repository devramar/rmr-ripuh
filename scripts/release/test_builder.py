"""Offline packaging and selection smoke tests; no Docker or Rust required."""
import argparse
import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_github_release as builder

class BuilderTests(unittest.TestCase):
    def test_selection(self):
        args = argparse.Namespace(all=False, target=None, product='all')
        self.assertEqual(len(builder.select(args, 'Linux')), 3)
        self.assertEqual(len(builder.select(args, 'Darwin')), 5)
        args.all = True
        with self.assertRaises(SystemExit):
            builder.select(args, 'Linux')

    def test_packages(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for target, spec in builder.TARGETS.items():
                binaries = root / target
                binaries.mkdir()
                for name in builder.binaries(target, spec['products']):
                    (binaries / (name + ('.exe' if target.startswith('windows-') else ''))).write_bytes(b'fixture')
                assets = builder.package(target, spec['products'], '1.0.0', binaries, root)
                self.assertEqual(len(assets), len(spec['products']))
                for asset in assets:
                    self.assertEqual(builder.pkg.sha256(root / asset['file']), asset['sha256'])

if __name__ == '__main__':
    unittest.main()
