import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from mirror_cnb_release import Asset, MirrorError, mirror_assets


class MirrorAssetsTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        path = Path(directory.name) / "test.zip"
        payload = b"frozen archive bytes"
        path.write_bytes(payload)
        self.asset = Asset(path, path.name, len(payload), hashlib.sha256(payload).hexdigest())

    def mirror(self, *, verify_only=False):
        return list(mirror_assets([self.asset], "test-token", "rust-v0.32.21", "rust-v0.32.21", "EaClip", verify_only))

    @patch("mirror_cnb_release.upload")
    @patch("mirror_cnb_release.get_release", return_value={"id": "r1", "assets": []})
    @patch("mirror_cnb_release.verify_public", return_value=True)
    def test_existing_verified_attachment_is_reused(self, _verify, _release, upload):
        self.assertEqual(self.mirror()[0]["status"], "reused")
        upload.assert_not_called()

    @patch("mirror_cnb_release.time.sleep")
    @patch("mirror_cnb_release.upload")
    @patch("mirror_cnb_release.get_release", return_value={"id": "r1", "assets": None})
    @patch("mirror_cnb_release.verify_public", side_effect=[False, False, True])
    def test_missing_attachment_is_uploaded_once_then_verified(self, verify, _release, upload, _sleep):
        self.assertEqual(self.mirror()[0]["status"], "uploaded")
        upload.assert_called_once_with("test-token", "r1", self.asset)
        self.assertEqual(verify.call_count, 3)

    @patch("mirror_cnb_release.time.sleep")
    @patch("mirror_cnb_release.upload")
    @patch("mirror_cnb_release.get_release", return_value={"id": "r1", "assets": [{"name": "test.zip"}]})
    @patch("mirror_cnb_release.verify_public", side_effect=[False, True])
    def test_registered_attachment_waits_for_public_download(self, _verify, _release, upload, _sleep):
        self.assertEqual(self.mirror()[0]["status"], "reused")
        upload.assert_not_called()

    @patch("mirror_cnb_release.upload")
    @patch("mirror_cnb_release.get_release")
    @patch("mirror_cnb_release.verify_public", return_value=False)
    def test_verify_only_missing_asset_cannot_create_release_or_upload(self, _verify, release, upload):
        with self.assertRaisesRegex(MirrorError, "missing"):
            self.mirror(verify_only=True)
        release.assert_not_called()
        upload.assert_not_called()

    @patch("mirror_cnb_release.upload")
    @patch("mirror_cnb_release.get_release", return_value={"id": "r1", "assets": []})
    @patch("mirror_cnb_release.verify_public", side_effect=MirrorError("different bytes"))
    def test_conflicting_attachment_is_never_overwritten(self, _verify, _release, upload):
        with self.assertRaisesRegex(MirrorError, "different bytes"):
            self.mirror()
        upload.assert_not_called()
