"""Guard the release entry points against re-enabling the retired storage mirror."""
import json
from pathlib import Path
import unittest


ROOT = Path(__file__).resolve().parents[2]


class ReleaseChannelsTest(unittest.TestCase):
    def test_default_release_uses_github_and_cnb(self):
        profile = json.loads((ROOT / "host/release-profile.json").read_text(encoding="utf-8"))
        defaults = profile["distributionDefaults"]
        self.assertTrue(defaults["github"])
        self.assertTrue(defaults["cnb"])
        self.assertFalse(defaults.get("bitiful"))
        workflows = ROOT / ".github/workflows"
        auto = (workflows / "auto-release.yml").read_text(encoding="utf-8")
        release = (workflows / profile["workflow"]).read_text(encoding="utf-8")
        self.assertIn("-f upload_cnb=true", auto)
        self.assertIn("uses: ./.github/workflows/mirror-cnb.yml", release)
        self.assertIn("uses: ./.github/workflows/notify-update-api.yml", release)
        self.assertIn("uses: ./.github/workflows/sync-website.yml", release)

    def test_retired_mirror_is_unreachable_from_release_entry_points(self):
        for path in [
            ".github/workflows/auto-release.yml",
            ".github/workflows/rust-release.yml",
            ".github/workflows/mirror-cnb.yml",
            "host/scripts/Publish-Dependency.ps1",
            "host/scripts/Publish-QuickerDependency.ps1",
            "host/scripts/mirror_cnb_release.py",
        ]:
            with self.subTest(path=path):
                text = (ROOT / path).read_text(encoding="utf-8").lower()
                for marker in ("bitiful", "downloads.alinko.cc", "eaclip_mirror_api", "mirror_host_dependencies"):
                    self.assertNotIn(marker, text, f"{path} references {marker}")
