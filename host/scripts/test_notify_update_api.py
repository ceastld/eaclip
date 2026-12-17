import io
import json
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

import notify_update_api as notify


def response(data=None):
    stream = io.BytesIO(json.dumps(data).encode())
    stream.status = 204 if data is None else 200
    return stream


class NotificationTests(unittest.TestCase):
    def setUp(self):
        self.tag = "rust-v0.32.11"
        self.stem = "eaclip-0.32.11-windows-x64"
        self.release = {
            "draft": False, "prerelease": False, "tag_name": self.tag,
            "html_url": f"https://github.com/ceastld/eaclip/releases/tag/{self.tag}",
            "assets": [{"name": self.stem + suffix, "size": 321, "state": "uploaded",
                        "digest": "sha256:" + "a" * 64}
                       for suffix in (".zip", ".SHA256SUMS.txt", ".build-info.json")],
        }
        url = f"https://quicker-pkgs.s3.bitiful.net/eaclip/{self.tag}/{self.stem}"
        self.manifest = {
            "product": "eaclip", "release": "0.32.11", "version": "0.32.11.0",
            "size": 321, "sha256": "a" * 64, "downloadUrl": url + ".zip",
            "sha256SumsUrl": url + ".SHA256SUMS.txt",
        }
        env = patch("notify_update_api.os.environ", {
            "RELEASE_TAG": self.tag, "GH_TOKEN": "reader", "DISPATCH_TOKEN": "sender",
            "PREFER_MIRROR": "false",
        })
        env.start()
        self.addCleanup(env.stop)

    @patch("notify_update_api.time.sleep")
    @patch("notify_update_api.urlopen")
    def test_first_notification_accepts_github_then_refresh_waits_for_verified_mirror(self, fetch, sleep):
        base = f"https://github.com/ceastld/eaclip/releases/download/{self.tag}/{self.stem}"
        github = dict(self.manifest, downloadUrl=base + ".zip", sha256SumsUrl=base + ".SHA256SUMS.txt")
        fetch.side_effect = [response(self.release), response(), response(github)]
        notify.main()
        sleep.assert_not_called()
        fetch.reset_mock()
        fetch.side_effect = [response(self.release), response(github), response(), response(github),
                             response(dict(self.manifest, sha256="0" * 64)), response(self.manifest)]
        with patch.dict(notify.os.environ, PREFER_MIRROR="true"):
            notify.main()
        self.assertEqual([c.args[0].get_method() for c in fetch.call_args_list],
                         ["GET", "GET", "POST", "GET", "GET", "GET"])
        self.assertEqual(sleep.call_count, 2)

    @patch.dict("notify_update_api.os.environ", PREFER_MIRROR="true")
    @patch("notify_update_api.urlopen")
    def test_refresh_skips_already_mirrored_and_verified_newer_versions(self, fetch):
        newer = json.loads(json.dumps(self.release).replace("0.32.11", "0.32.12"))
        manifest = json.loads(json.dumps(self.manifest).replace("0.32.11", "0.32.12"))
        fetch.side_effect = [response(self.release), response(self.manifest),
                             response(self.release), response(manifest), response(newer)]
        notify.main()
        notify.main()
        self.assertEqual(fetch.call_count, 5)
        self.assertTrue(all(c.args[0].get_method() == "GET" for c in fetch.call_args_list))

    @patch("notify_update_api.time.sleep")
    @patch("notify_update_api.urlopen")
    def test_scoped_tokens_rate_limit_and_stale_api(self, fetch, sleep):
        fetch.side_effect = [
            HTTPError("url", 403, "rate limit exceeded", {"Retry-After": "3"}, None),
            response(self.release), response(),
            response(dict(self.manifest, release="0.32.9", version="0.32.9.0")),
            response(self.manifest),
        ]
        notify.main()
        requests = [call.args[0] for call in fetch.call_args_list]
        self.assertEqual([req.get_header("Authorization") for req in requests],
                         ["Bearer reader", "Bearer reader", "Bearer sender", None, None])
        self.assertEqual([call.args[0] for call in sleep.call_args_list], [3, 10])
        self.assertEqual(requests[2].full_url, notify.DISPATCH)
        self.assertEqual(json.loads(requests[2].data)["client_payload"]["tag"], self.tag)

    @patch("notify_update_api.urlopen")
    def test_late_notification_also_checks_the_newer_release_digest(self, fetch):
        newer = json.loads(json.dumps(self.release).replace("0.32.11", "0.32.12"))
        newer["assets"][0]["digest"] = "sha256:" + "b" * 64
        manifest = json.loads(json.dumps(self.manifest).replace("0.32.11", "0.32.12"))
        manifest["sha256"] = "b" * 64
        fetch.side_effect = [response(self.release), response(), response(manifest), response(newer)]
        notify.main()
        self.assertTrue(fetch.call_args.args[0].full_url.endswith("/tags/rust-v0.32.12"))

    @patch("notify_update_api.urlopen")
    def test_ambiguous_dispatch_is_not_sent_twice(self, fetch):
        fetch.side_effect = [response(self.release), TimeoutError(), response(self.manifest)]
        notify.main()
        self.assertEqual(fetch.call_count, 3)

    @patch("notify_update_api.urlopen")
    def test_arm_only_published_event_does_not_dispatch_or_poll_x64(self, fetch):
        arm = json.loads(json.dumps(self.release).replace("windows-x64", "windows-arm64"))
        fetch.side_effect = [response(arm)]
        with patch.dict(notify.os.environ, {"DISPATCH_TOKEN": ""}):
            notify.main()
        self.assertEqual(fetch.call_count, 1)
        self.assertEqual(fetch.call_args.args[0].get_method(), "GET")
        # Late x64 confirmation still requires an x64 archive even for a newer version.
        with self.assertRaises(ValueError):
            notify.verified_archive(arm, self.tag)
        for rows in ([], arm["assets"][1:], arm["assets"] + [self.release["assets"][1]]):
            with self.assertRaises(ValueError):
                notify.verified_archive(dict(arm, assets=rows), self.tag, skip_arm_only=True)

    def test_cli_sidecar_and_arm_files_do_not_replace_the_x64_archive(self):
        arm = json.loads(json.dumps(self.release).replace("windows-x64", "windows-arm64"))
        cli = dict(self.release["assets"][0], name=self.stem + "-cli.zip")
        mixed = dict(self.release, assets=[cli, *arm["assets"], *self.release["assets"]])
        self.assertEqual(notify.verified_archive(mixed, self.tag, skip_arm_only=True)["name"], self.stem + ".zip")
        with self.assertRaises(ValueError):
            notify.verified_archive(dict(self.release, assets=[cli, *arm["assets"]]), self.tag, skip_arm_only=True)

    def test_release_identity_and_download_metadata(self):
        archive = notify.verified_archive(self.release, self.tag)
        for patch_data in ({"draft": True}, {"prerelease": True}, {"assets": [archive]},
                           {"tag_name": "rust-v0.32.10"}, {"html_url": "https://example.org"}):
            with self.assertRaises(ValueError):
                notify.verified_archive(dict(self.release, **patch_data), self.tag)
        for key, value in (("product", "other"), ("size", 12), ("sha256", "0" * 64),
                           ("downloadUrl", "https://example.org"), ("version", "0.32.10.0")):
            self.assertFalse(notify.matches(dict(self.manifest, **{key: value}), "0.32.11", archive))

    @patch("notify_update_api.time.monotonic", side_effect=[0, 301])
    @patch("notify_update_api.urlopen")
    def test_accepted_dispatch_alone_is_not_success(self, fetch, _):
        fetch.side_effect = [response(self.release), response(), response({"product": "other"})]
        with self.assertRaisesRegex(RuntimeError, "did not confirm"):
            notify.main()
