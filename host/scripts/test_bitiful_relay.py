"""Release API boundary tests use no external services."""
from io import BytesIO
import json
from pathlib import Path
import time
import tempfile
import unittest
from unittest.mock import patch

import bitiful_relay as relay
import bitiful_relay_worker as worker


TAG = "rust-v0.32.16"
NAME = "eaclip-0.32.16-windows-x64.zip"
KEY = f"eaclip/{TAG}/{NAME}"
BODY = b"frozen payload"
QUERY = ("X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=test&X-Amz-Date=test"
         "&X-Amz-Expires=300&X-Amz-SignedHeaders=content-md5%3Bhost%3Bif-none-match"
         "&X-Amz-Signature=fixture")
ITEM = dict(worker.checksums(BytesIO(BODY)), key=KEY, query=QUERY)


class RelayTests(unittest.TestCase):
    def test_known_source_and_restricted_destination(self):
        url = f"https://github.com/ceastld/eaclip/releases/download/{TAG}/{NAME}"
        self.assertEqual(worker.source(KEY), url)
        self.assertEqual(worker.source("eaclip/relay-tests/" + "a" * 32 + "/" + NAME), url)
        for key in ("eaclip/../" + NAME, "eaclip/rust-v0.32.17/" + NAME, "other/" + NAME,
                    KEY + "?versionId=x", KEY + "/../" + NAME, KEY.replace("x64", "arm64")):
            with self.assertRaises(ValueError):
                worker.source(key)
        for redirect in ("http://objects.githubusercontent.com/file", "https://example.org/file"):
            with self.assertRaises(ValueError):
                worker.ReleaseRedirect().redirect_request(None, None, 302, "", {}, redirect)

    @patch("bitiful_relay_worker.build_opener")
    def test_relay_rechecks_bytes_and_scope(self, opener):
        opener.return_value.open.side_effect = lambda *a, **kw: BytesIO(BODY)
        stream = BytesIO()
        worker.fetch(ITEM, stream)
        self.assertEqual(stream.read(), BODY)
        for bad in ({"sha256": "0" * 64}, {"size": len(BODY) - 1}, {"md5": "wrong"},
                    {"query": QUERY + "&acl=public-read"}, {"query": QUERY.replace("300", "3600")},
                    {"query": QUERY.replace("%3Bif-none-match", "")}):
            with self.assertRaises(ValueError):
                worker.fetch(dict(ITEM, **bad), BytesIO())

    @patch("bitiful_relay_worker.http.client.HTTPSConnection")
    def test_only_put_to_fixed_host_with_integrity_headers(self, connect):
        conn = connect.return_value
        conn.getresponse.return_value.status = 412
        self.assertEqual(worker.put(ITEM, BytesIO(BODY)), 412)
        connect.assert_called_once_with("s3.bitiful.net", timeout=90)
        self.assertEqual(conn.request.call_args.args, ("PUT", f"/quicker-pkgs/{KEY}?{QUERY}"))
        headers = conn.request.call_args.kwargs["headers"]
        self.assertEqual(headers["If-None-Match"], "*")
        self.assertEqual(headers["Content-MD5"], ITEM["md5"])
        conn.close.assert_called_once()

    @patch("bitiful_relay.os.environ", {"EACLIP_MIRROR_API": "{}"})
    @patch("bitiful_relay.signed_request", return_value=ITEM)
    @patch("bitiful_relay.invoke")
    @patch("bitiful_relay.put", return_value=200)
    def test_direct_only_before_handoff(self, direct, invoke, sign):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / NAME
            path.write_bytes(BODY)
            invoke.side_effect = [0, relay.UNKNOWN, TimeoutError(), relay.DIRECT]
            for expected in (0, relay.UNKNOWN, relay.UNKNOWN):
                self.assertEqual(relay.main(path, KEY, ITEM["sha256"]), expected)
                direct.assert_not_called()
            self.assertEqual(relay.main(path, KEY, ITEM["sha256"]), 0)
            direct.assert_called_once()

    def test_signatures_bind_body_expiry_and_nonce(self):
        auth = worker.Authenticator(b"fixture")
        now = int(time.time())
        body = json.dumps(dict(ITEM, issued=now, nonce="1" * 32)).encode()
        header = worker.sign(b"fixture", body)
        for wrong in (b"{}", body + b" "):
            with self.assertRaises(ValueError):
                auth.verify(wrong, header)
        self.assertEqual(auth.verify(body, header)["key"], KEY)
        with self.assertRaises(ValueError):
            auth.verify(body, header)
        for issued in (now - 70, now + 70):
            stale = json.dumps(dict(ITEM, issued=issued, nonce="2" * 32)).encode()
            with self.assertRaises(ValueError):
                auth.verify(stale, worker.sign(b"fixture", stale))

    @patch("bitiful_relay.connection")
    def test_https_handoff_and_connection_failure(self, connect):
        conn = connect.return_value
        response = conn.getresponse.return_value
        response.status = 200
        response.read.return_value = b'{"status":200,"fetchMs":100,"uploadMs":400}'
        cfg = {"hmac": "fe" * 32}
        self.assertEqual(relay.invoke(cfg, ITEM), 0)
        sent = conn.request.call_args
        self.assertEqual(sent.args, ("POST", "/v1/eaclip/mirror"))
        self.assertEqual(sent.kwargs["headers"]["Authorization"],
                         worker.sign(bytes.fromhex(cfg["hmac"]), sent.kwargs["body"]))
        response.status = 401
        self.assertEqual(relay.invoke(cfg, ITEM), relay.UNKNOWN)
        conn.connect.side_effect = TimeoutError()
        self.assertEqual(relay.invoke(cfg, ITEM), relay.DIRECT)
        self.assertEqual(conn.request.call_count, 2)

    @patch("bitiful_relay_worker.put")
    @patch("bitiful_relay_worker.fetch", side_effect=ValueError(QUERY))
    def test_bad_release_never_puts_or_echoes_the_signature(self, fetch, put):
        self.assertEqual(worker.transfer(ITEM), {"error": "ValueError", "stage": "fetch"})
        put.assert_not_called()
