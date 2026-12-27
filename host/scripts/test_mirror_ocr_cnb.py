import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import mirror_ocr_cnb as mirror


class OcrCnbMirrorTest(unittest.TestCase):
    def test_exact_pinned_resource_set(self):
        specs, members = mirror.load_specs()
        self.assertEqual(len(specs), 9)
        self.assertEqual(len(members), 4)
        self.assertEqual(specs["onnxruntime-win-x64-1.24.4-runtime.zip"]["bytes"], 5294996)
        self.assertEqual(specs["ppocrv6-tiny-det.onnx"]["bytes"], 1780590)
        self.assertEqual(specs["ppocrv6-small-rec.onnx"]["bytes"], 21159378)
        self.assertTrue(all(row["url"] == mirror.PREFIX + name for name, row in specs.items()))
        self.assertTrue(all("bitiful" not in row["url"] for row in specs.values()))

    @patch("mirror_ocr_cnb.fetch", side_effect=mirror.MirrorError("network"))
    def test_failed_migration_does_not_publish_unverified_asset(self, fetch):
        specs, members = mirror.load_specs()
        name = "ppocrv6-tiny-det.onnx"
        with TemporaryDirectory() as directory, self.assertRaises(mirror.MirrorError):
            mirror.stage(name, specs[name], members, Path(directory))
        self.assertEqual(fetch.call_count, 2)


if __name__ == "__main__":
    unittest.main()
