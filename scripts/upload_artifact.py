#!/usr/bin/env python3
"""Upload a RIPUH application artifact through the restricted deploy account.

The payload archive and checksum are uploaded first. The empty .ready marker is
uploaded only after both transfers succeed, which is the server-side activation
boundary consumed by ripuh-updater.path.
"""
from __future__ import annotations

import argparse
import hashlib
import subprocess
import tempfile
from pathlib import Path


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", required=True, help="VM hostname or IP address")
    parser.add_argument("--identity", required=True, type=Path, help="SSH private key / PEM path")
    parser.add_argument("--user", default="deploy")
    parser.add_argument("--port", type=int, default=22)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--artifact", type=Path, help="artifact .tar.gz to upload")
    source.add_argument("--latest", type=Path, metavar="DIR", help="upload newest *.tar.gz in this directory")
    return parser.parse_args()


def choose_artifact(args: argparse.Namespace) -> Path:
    if args.artifact is not None:
        artifact = args.artifact
    else:
        candidates = [p for p in args.latest.glob("*.tar.gz") if p.is_file()]
        if not candidates:
            raise SystemExit(f"no .tar.gz artifacts found in {args.latest}")
        artifact = max(candidates, key=lambda p: (p.stat().st_mtime_ns, p.name))
    artifact = artifact.resolve()
    if not artifact.is_file() or not artifact.name.endswith(".tar.gz"):
        raise SystemExit(f"artifact is not a .tar.gz regular file: {artifact}")
    return artifact


def checksum_path(artifact: Path) -> Path:
    return Path(str(artifact) + ".sha256")


def verify_checksum(artifact: Path, checksum: Path) -> None:
    if not checksum.is_file():
        raise SystemExit(f"checksum file is missing: {checksum}")
    expected = checksum.read_text(encoding="utf-8").split()
    if not expected or len(expected[0]) != 64:
        raise SystemExit(f"invalid SHA-256 file: {checksum}")
    digest = hashlib.sha256()
    with artifact.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    actual = digest.hexdigest()
    if actual.lower() != expected[0].lower():
        raise SystemExit(f"checksum mismatch for {artifact.name}: expected {expected[0]}, got {actual}")


def scp_base(args: argparse.Namespace) -> list[str]:
    if not args.identity.is_file():
        raise SystemExit(f"SSH identity file is missing: {args.identity}")
    if not (1 <= args.port <= 65535):
        raise SystemExit("--port must be between 1 and 65535")
    return [
        "scp",
        "-P",
        str(args.port),
        "-i",
        str(args.identity.resolve()),
        "-o",
        "BatchMode=yes",
    ]


def upload(args: argparse.Namespace, artifact: Path) -> None:
    checksum = checksum_path(artifact)
    verify_checksum(artifact, checksum)
    base = artifact.name.removesuffix(".tar.gz")
    remote = f"{args.user}@{args.host}"
    scp = scp_base(args)

    subprocess.run(
        [*scp, str(artifact), str(checksum), f"{remote}:/incoming/payloads/"],
        check=True,
    )

    with tempfile.TemporaryDirectory(prefix="ripuh-ready-") as tmp:
        ready = Path(tmp) / f"{base}.ready"
        ready.write_bytes(b"")
        subprocess.run(
            [*scp, str(ready), f"{remote}:/incoming/ready/{ready.name}"],
            check=True,
        )

    print(f"uploaded {artifact.name}")
    print(f"activated with {base}.ready")


def main() -> int:
    args = parse_args()
    artifact = choose_artifact(args)
    upload(args, artifact)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
