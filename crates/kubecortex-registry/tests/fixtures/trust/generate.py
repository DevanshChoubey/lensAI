#!/usr/bin/env python3
"""Writes the signed test fixtures in this directory, for the registry's trust tests.

A one-off signer for test data only. Every seed below is written in this file, so anyone can
sign with these keys: nothing but a test may trust them. The pinned root (`root.json`) is not
written here. It is lensAI's own root and is left as it is.

The seeds are the ones `trust::testing` in `crates/lensai-registry/src/extensions/trust.rs`
uses. A seed is the byte repeated 32 times, as an Ed25519 private key. The key ID of a key is
the SHA-256 of its 32 public-key bytes, in lowercase hex. A DSSE document signs
`"DSSEv1 {len(type)} {type} {len(payload)} {payload}"`. A release manifest or a package's
`digests.json` is signed as raw bytes, 64 signature bytes in its `.sig` file.

Run it from anywhere, with the `cryptography` package installed:

    python3 crates/lensai-registry/tests/fixtures/trust/generate.py
"""

import base64
import hashlib
import json
import os

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.dirname(HERE)

CATALOG_SEED = 0xC1
EXAMPLE_SEED = 0xE1
TEST_PUBLISHER_SEED = 0x62
LENSAI_APPS_SEED = 0xD1

CATALOG_TYPE = "application/vnd.lensai.catalog+json"
PUBLISHER_TYPE = "application/vnd.lensai.publisher+json"


def seed_key(byte):
    return Ed25519PrivateKey.from_private_bytes(bytes([byte]) * 32)


def public_bytes(key):
    return key.public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw
    )


def key_id(key):
    return hashlib.sha256(public_bytes(key)).hexdigest()


def key_spec(key):
    return {
        "keytype": "ed25519",
        "scheme": "ed25519",
        "keyval": {"public": public_bytes(key).hex()},
    }


def pae(payload_type, payload):
    kind = payload_type.encode()
    return b"DSSEv1 %d %s %d %s" % (len(kind), kind, len(payload), payload)


def envelope(payload_type, payload, keys):
    """A DSSE envelope: `payload` signed by each of `keys` under `payload_type`."""
    message = pae(payload_type, payload)
    return {
        "payloadType": payload_type,
        "payload": base64.b64encode(payload).decode(),
        "signatures": [
            {
                "keyid": key_id(key),
                "sig": base64.b64encode(key.sign(message)).decode(),
            }
            for key in keys
        ],
    }


def publisher(pub_id, name, key, namespace):
    """A publisher delegation, signed by the catalog role."""
    document = {
        "_type": "publisher",
        "version": 1,
        "id": pub_id,
        "name": name,
        "keys": [key_spec(key)],
        "namespaces": [namespace],
    }
    payload = json.dumps(document, indent=2).encode()
    return envelope(PUBLISHER_TYPE, payload, [seed_key(CATALOG_SEED)])


def write_json(name, value):
    with open(os.path.join(HERE, name), "w") as out:
        out.write(json.dumps(value, indent=2) + "\n")


def write_bytes(path, data):
    with open(path, "wb") as out:
        out.write(data)


def read(path):
    with open(path, "rb") as source:
        return source.read()


def main():
    catalog_key = seed_key(CATALOG_SEED)
    example = seed_key(EXAMPLE_SEED)
    test_publisher = seed_key(TEST_PUBLISHER_SEED)
    lensai_apps = seed_key(LENSAI_APPS_SEED)

    # The publisher delegations, and the bundle the test root ships.
    lensai = publisher("lensai", "lensai", lensai_apps, "org.lensai")
    example_labs = publisher("example", "Example Labs", example, "com.example-labs")
    tests_publisher = publisher(
        "test-publisher", "Test Publisher", test_publisher, "test.signed"
    )
    write_bytes(os.path.join(HERE, "lensai-apps.pub"), public_bytes(lensai_apps))
    write_json("lensai.json", lensai)
    write_json("example.json", example_labs)
    write_json("test-publisher.json", tests_publisher)
    write_json("publishers.json", [lensai, tests_publisher])

    # A release in Example Labs' namespace, signed with a signature that names its key.
    manifest = read(os.path.join(FIXTURES, "argocd-0.3.0-manifest.json"))
    release = manifest.replace(b'"org.lensai.argocd"', b'"com.example-labs.argocd"')
    write_bytes(os.path.join(HERE, "example-release.json"), release)
    keyed = {"keyid": key_id(example), "sig": base64.b64encode(example.sign(release)).decode()}
    write_json("example-release.json.sig", keyed)

    # The unsigned fixture's entries, signed for a host that trusts the test root. It expires
    # in 2100, so a test that reads it does not start failing on a date.
    unsigned = json.loads(read(os.path.join(FIXTURES, "extension-catalog.json")))
    document = {
        "_type": "catalog",
        "schemaVersion": 2,
        "version": 1,
        "expires": "2100-01-01T00:00:00Z",
        "publishers": [lensai, example_labs],
        "extensions": unsigned["extensions"],
    }
    catalog = envelope(
        CATALOG_TYPE, json.dumps(document, indent=2).encode(), [catalog_key]
    )
    write_json("../extension-catalog.signed.json", catalog)

    # Release manifests: 64 raw signature bytes, made with the lensai test release key.
    for name in ["argocd-0.3.0-manifest", "flux-0.4.0-manifest", "argocd-manifest"]:
        raw = read(os.path.join(FIXTURES, name + ".json"))
        write_bytes(os.path.join(FIXTURES, name + ".sig"), lensai_apps.sign(raw))

    # The signed package's digest list, by the test publisher.
    digests = read(os.path.join(FIXTURES, "packages", "signed", "digests.json"))
    write_bytes(
        os.path.join(FIXTURES, "packages", "signed", "digests.json.sig"),
        test_publisher.sign(digests),
    )


if __name__ == "__main__":
    main()
