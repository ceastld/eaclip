import io
import json
import unittest
from unittest.mock import patch

import verify_release_site as site


def pages(version):
    tag = "rust-v" + version
    link = f"https://github.com/ceastld/eaclip/releases/tag/{tag}"
    base = f"https://github.com/ceastld/eaclip/releases/download/{tag}/eaclip-{version}-windows-x64"
    html = f'<a href={base}-setup.exe>Setup</a><a class="zip" href="{base}.zip">Zip</a>'
    return {
        site.SITE + "/docs/changelog/": f'<h2><a href={link}>EaClip {version}</a></h2>',
        site.SITE + "/": html,
        site.SITE + "/download/": html,
        site.LATEST: json.dumps({
            "draft": False, "prerelease": False, "tag_name": tag, "html_url": link,
            "assets": [{"browser_download_url": base + end, "state": "uploaded", "size": 42}
                       for end in ("-setup.exe", ".zip")],
        }),
    }


class WebsiteTests(unittest.TestCase):
    def setUp(self):
        env = patch.dict(site.os.environ, {"RELEASE_TAG": "rust-v0.34.17", "GH_TOKEN": "reader"})
        env.start()
        self.addCleanup(env.stop)

    @patch("verify_release_site.time.sleep")
    @patch("verify_release_site.urlopen")
    def test_wait_for_cache_and_keep_token_on_github(self, fetch, sleep):
        fetch.side_effect = [TimeoutError()] + [
            io.BytesIO(html.encode()) for version in ("0.34.9", "0.34.17")
            for url, html in pages(version).items() if version == "0.34.17" or url != site.LATEST
        ]
        site.main()
        self.assertEqual(sleep.call_count, 2)
        for call in fetch.call_args_list:
            request = call.args[0]
            self.assertEqual(request.get_header("Authorization"),
                             "Bearer reader" if request.full_url == site.LATEST else None)

    def test_first_real_links_must_agree_across_all_pages(self):
        current, old = pages("0.34.17"), pages("0.34.15")
        for url in current.keys() - {site.LATEST}:
            with self.subTest(url=url):
                stale = {**current, url: old[url] + current[url]}
                with patch.object(site, "read", side_effect=stale.__getitem__):
                    self.assertFalse(site.check("0.34.17")[0])
        url = site.SITE + "/download/"
        for html in (f'<script>{current[url]}</script>', current[url].replace(".zip", "-cli.zip"),
                     current[url].replace("eaclip-0.34.17", "eaclip-0.34.15", 1),
                     current[url].replace("github.com", "example.org", 1)):
            with patch.object(site, "read", side_effect={**current, url: html}.__getitem__):
                self.assertFalse(site.check("0.34.17")[0])

    def test_retry_accepts_only_published_latest_with_both_packages(self):
        newer = pages("0.34.18")
        release = json.loads(newer[site.LATEST])
        with patch.object(site, "read", side_effect=newer.__getitem__):
            self.assertTrue(site.check("0.34.17")[0])
            for change in ({"draft": True}, {"prerelease": True}, {"tag_name": "rust-v0.34.17"},
                           {"assets": release["assets"][:1]}, {"assets": release["assets"][1:]}):
                newer[site.LATEST] = json.dumps({**release, **change})
                self.assertFalse(site.check("0.34.17")[0])

    @patch("verify_release_site.time.monotonic", side_effect=[0, 301])
    @patch("verify_release_site.read", side_effect=pages("0.34.13").__getitem__)
    def test_timeout_reports_stale_links_and_safe_retry(self, _read, _time):
        with self.assertRaisesRegex(RuntimeError, r"rust-v0\.34\.17.*0\.34\.13.*only the website"):
            site.main()

    @patch("verify_release_site.read")
    def test_invalid_tag_fails_before_network_access(self, read):
        with patch.dict(site.os.environ, {"RELEASE_TAG": "rust-v0.34.17-rc1"}):
            with self.assertRaises(ValueError):
                site.main()
        read.assert_not_called()


if __name__ == "__main__":
    unittest.main()
