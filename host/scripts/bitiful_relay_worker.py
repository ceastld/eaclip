"""HTTPS mirror API. Only public eaclip release attachments can be copied."""
import asyncio
import base64
import hashlib
import hmac
import http.client
import json
import os
import re
from pathlib import Path
import ssl
import tempfile
import time
from urllib.parse import parse_qs, urlsplit
from urllib.request import HTTPRedirectHandler, build_opener


BUCKET = "quicker-pkgs"
HOST = "s3.bitiful.net"
ROUTE = "/v1/eaclip/mirror"


def source(key):
    name = key.rsplit("/", 1)[-1]
    match = re.fullmatch(r"eaclip-([0-9]+\.[0-9]+\.[0-9]+)-windows-x64"
                         r"(?:\.zip|\.build-info\.json|\.SHA256SUMS\.txt|-setup\.exe|-setup\.sha256)", name)
    if not match:
        raise ValueError("Unexpected attachment")
    tag = "rust-v" + match[1]
    if key != f"eaclip/{tag}/{name}" and not re.fullmatch(
            r"eaclip/relay-tests/[0-9a-f]{32}/" + re.escape(name), key):
        raise ValueError("Unexpected destination")
    return f"https://github.com/ceastld/eaclip/releases/download/{tag}/{name}"


def checksums(stream, output=None, limit=128 * 1024 * 1024):
    sha = hashlib.sha256()
    md5 = hashlib.md5(usedforsecurity=False)
    size = 0
    while chunk := stream.read(1024 * 1024):
        size += len(chunk)
        if size > limit:
            raise ValueError("Oversized attachment")
        sha.update(chunk)
        md5.update(chunk)
        if output is not None:
            output.write(chunk)
    return {"size": size, "sha256": sha.hexdigest(), "md5": base64.b64encode(md5.digest()).decode("ascii")}


class ReleaseRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        target = urlsplit(newurl)
        if target.scheme != "https" or target.netloc not in (
                "release-assets.githubusercontent.com", "objects.githubusercontent.com"):
            raise ValueError("Unexpected release redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def fetch(item, stream):
    url = source(item["key"])
    size = item["size"]
    if type(size) is not int or not 0 < size <= 128 * 1024 * 1024:
        raise ValueError("Invalid size")
    query = item["query"]
    if not re.fullmatch(r"[A-Za-z0-9%&=._~-]{1,4096}", query):
        raise ValueError("Invalid signature parameters")
    fields = parse_qs(query, strict_parsing=True, max_num_fields=10)
    if (set(fields) != {"X-Amz-Algorithm", "X-Amz-Credential", "X-Amz-Date", "X-Amz-Expires",
                        "X-Amz-SignedHeaders", "X-Amz-Signature"}
            or any(len(values) != 1 for values in fields.values())
            or fields["X-Amz-SignedHeaders"] != ["content-md5;host;if-none-match"]
            or fields["X-Amz-Expires"] != ["300"]):
        raise ValueError("Unexpected PUT scope")
    with build_opener(ReleaseRedirect()).open(url, timeout=30) as response:
        actual = checksums(response, stream, size)
    if any(item[k] != value for k, value in actual.items()):
        raise ValueError("Unexpected release bytes")
    stream.seek(0)


def put(item, stream):
    # Never redirect signed uploads or echo a storage error containing credentials.
    conn = http.client.HTTPSConnection(HOST, timeout=90)
    try:
        conn.request("PUT", f"/{BUCKET}/{item['key']}?{item['query']}", body=stream, headers={
            "Content-Length": str(item["size"]), "Content-MD5": item["md5"], "If-None-Match": "*"})
        return conn.getresponse().status
    finally:
        conn.close()


def sign(secret, body):
    return "HMAC-SHA256 " + hmac.new(secret, b"POST " + ROUTE.encode("ascii") + b"\n" + body,
                                     hashlib.sha256).hexdigest()


class Authenticator:
    def __init__(self, secret):
        self.secret = secret
        self.used = {}

    def verify(self, body, authorization):
        if not authorization.isascii() or not hmac.compare_digest(sign(self.secret, body), authorization):
            raise ValueError("Invalid signature")
        item = json.loads(body)
        now = int(time.time())
        if (not isinstance(item, dict) or type(item.get("issued")) is not int
                or abs(now - item["issued"]) > 60 or not isinstance(item.get("nonce"), str)
                or not re.fullmatch(r"[a-f0-9]{32}", item["nonce"])):
            raise ValueError("Invalid request")
        self.used = {n: deadline for n, deadline in self.used.items() if deadline >= now}
        if item["nonce"] in self.used:
            raise ValueError("Replayed request")
        self.used[item["nonce"]] = item["issued"] + 60
        return item


def transfer(item):
    stage = "fetch"
    try:
        with tempfile.TemporaryFile() as stream:
            started = time.monotonic()
            fetch(item, stream)
            sending = time.monotonic()
            stage = "put"
            status = put(item, stream)
            return {"status": status, "fetchMs": round(1000 * (sending - started)),
                    "uploadMs": round(1000 * (time.monotonic() - sending))}
    except Exception as error:
        return {"stage": stage, "error": type(error).__name__}


def serve():
    from aiohttp import web

    credentials = Path(os.environ["CREDENTIALS_DIRECTORY"])
    auth = Authenticator(bytes.fromhex((credentials / "hmac").read_text().strip()))
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.minimum_version = ssl.TLSVersion.TLSv1_2
    tls.load_cert_chain(credentials / "cert.pem", credentials / "key.pem")
    slots = asyncio.Semaphore(4)

    async def mirror(request):
        if request.content_type != "application/json" or request.headers.get("Content-Encoding"):
            raise web.HTTPUnsupportedMediaType()
        if request.content_length is None or not 0 < request.content_length < 8192:
            raise web.HTTPBadRequest()
        try:
            body = await asyncio.wait_for(request.read(), timeout=10)
            item = auth.verify(body, request.headers.get("Authorization", ""))
        except (ValueError, TimeoutError):
            raise web.HTTPUnauthorized() from None
        if slots.locked():
            raise web.HTTPTooManyRequests()
        async with slots:
            result = await asyncio.to_thread(transfer, item)
        ok = 200 <= result.get("status", 0) < 300
        return web.json_response(result, status=200 if ok else 502)

    async def health(request):
        return web.json_response({"ok": True})

    app = web.Application(client_max_size=8192, handler_args={"auto_decompress": False})
    app.router.add_get("/healthz", health)
    app.router.add_post(ROUTE, mirror)
    web.run_app(app, host="0.0.0.0", port=9443, ssl_context=tls, access_log=None,
                keepalive_timeout=10, shutdown_timeout=150)


if __name__ == "__main__":
    serve()
