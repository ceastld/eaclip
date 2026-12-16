"""Send a single short-lived, content-bound Bitiful PUT to the release API."""
import http.client
import ipaddress
import json
import os
from pathlib import Path
import secrets
import ssl
import sys
import time
from urllib.parse import urlsplit

from bitiful_relay_worker import BUCKET, HOST, ROUTE, checksums, put, sign, source


# Once an API request may have arrived, only readback can resolve its outcome.
DIRECT = 75
UNKNOWN = 1


def signed_request(path, key, digest):
    import botocore.session
    from botocore.config import Config

    source(key)
    if os.environ["BITIFUL_BUCKET_NAME"] != BUCKET or Path(path).name != key.rsplit("/", 1)[-1]:
        raise ValueError("Unexpected bucket or file")
    with open(path, "rb") as stream:
        item = checksums(stream)
    if item["sha256"] != digest:
        raise ValueError("Frozen file changed")
    client = botocore.session.get_session().create_client(
        "s3", region_name="us-east-1", endpoint_url="https://" + HOST,
        aws_access_key_id=os.environ["BITIFUL_ACCESS_KEY"],
        aws_secret_access_key=os.environ["BITIFUL_SECRET_KEY"],
        config=Config(signature_version="s3v4", s3={"addressing_style": "path"}))
    url = client.generate_presigned_url("put_object", ExpiresIn=300, Params={
        "Bucket": BUCKET, "Key": key, "ContentMD5": item["md5"], "IfNoneMatch": "*",
    })
    return dict(item, key=key, query=urlsplit(url).query)


def connection(config):
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    tls.load_verify_locations(cadata=config["cert"])
    return http.client.HTTPSConnection(str(ipaddress.IPv4Address(config["host"])), port=9443,
                                       timeout=8, context=tls)


def invoke(config, item):
    body = json.dumps(dict(item, issued=int(time.time()), nonce=secrets.token_hex(16))).encode("ascii")
    authorization = sign(bytes.fromhex(config["hmac"]), body)
    conn = connection(config)
    try:
        try:
            conn.connect()
        except ssl.SSLError:
            raise
        except OSError:
            return DIRECT
        conn.sock.settimeout(175)
        conn.request("POST", ROUTE, body=body, headers={
            "Content-Type": "application/json", "Authorization": authorization})
        response = conn.getresponse()
        if response.status not in (200, 502):
            print(f"Mirror API returned HTTP {response.status}")
            return UNKNOWN
        result = json.loads(response.read(4096))
        if "status" not in result:
            print("Mirror API failed during " + ("download" if result.get("stage") == "fetch" else "upload"))
            return UNKNOWN
        status = int(result["status"])
        print(f"Relay PUT {status} fetch={int(result['fetchMs'])}ms upload={int(result['uploadMs'])}ms")
        return 0 if response.status == 200 and 200 <= status < 300 else UNKNOWN
    finally:
        conn.close()


def main(path, key, digest):
    try:
        config = json.loads(os.environ["EACLIP_MIRROR_API"])
        item = signed_request(path, key, digest)
        result = invoke(config, item)
        if result == DIRECT:
            print("Relay unavailable before handoff, using a direct signed PUT", flush=True)
            with open(path, "rb") as stream:
                return 0 if 200 <= put(item, stream) < 300 else UNKNOWN
        return result
    except Exception as error:
        print(f"Relay transport failed ({type(error).__name__}), check remote bytes")
        return UNKNOWN


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
