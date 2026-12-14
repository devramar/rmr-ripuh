#!/usr/bin/env python3
"""Run the RIPUH 1.0 source, quality, and distribution release gate."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(command: list[str], *, env: dict[str, str] | None = None) -> None:
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, env=env, check=True)


def git_status() -> str:
    return subprocess.check_output(
        ["git", "status", "--porcelain", "--untracked-files=all"],
        cwd=ROOT,
        text=True,
    ).strip()


def require_clean_worktree(stage: str) -> None:
    status = git_status()
    if status:
        raise SystemExit(f"release gate requires a clean Git worktree {stage}:\n{status}")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def package_version() -> str:
    with (ROOT / "Cargo.toml").open("rb") as handle:
        data = tomllib.load(handle)
    return str(data["package"]["version"])


def check_version_alignment(version: str) -> None:
    expected = [
        ROOT / "README.md",
        ROOT / "MILESTONE_STATUS.md",
        ROOT / "CHANGELOG.md",
    ]
    missing = [
        str(path.relative_to(ROOT))
        for path in expected
        if version not in path.read_text()
    ]
    if missing:
        raise SystemExit(
            f"release version {version} is missing from: {', '.join(missing)}"
        )


def verify_checksum_sidecar(path: Path) -> None:
    sidecar = Path(str(path) + ".sha256")
    if not sidecar.is_file():
        raise SystemExit(f"missing checksum sidecar for {path}")
    expected = sidecar.read_text().split()[0].lower()
    actual = sha256(path)
    if expected != actual:
        raise SystemExit(f"checksum mismatch for {path}: {expected} != {actual}")


def verify_distribution(version: str, product: str) -> None:
    dist = ROOT / "dist"
    if product in {"all", "ripuh"}:
        latest = json.loads((dist / "ripuh" / "latest.json").read_text())
        if latest["version"] != version:
            raise SystemExit("ripuh latest.json version does not match Cargo.toml")
        artifact = dist / "ripuh" / latest["artifact"]
        if not artifact.is_file():
            raise SystemExit(f"missing RIPUH distribution artifact: {artifact}")
        verify_checksum_sidecar(artifact)

    if product in {"all", "ripuhdev"}:
        latest = json.loads((dist / "ripuhdev" / "latest.json").read_text())
        if latest["version"] != version:
            raise SystemExit("ripuhdev latest.json version does not match Cargo.toml")
        binary = dist / "ripuhdev" / latest["artifact"]
        if not binary.is_file():
            raise SystemExit(f"missing ripuhdev distribution binary: {binary}")
        verify_checksum_sidecar(binary)
        for sibling in [
            "install",
            "update",
            "uninstall",
            "manifest.json",
            "README.md",
            "CHANGELOG.md",
            "LICENSE",
        ]:
            if not (binary.parent / sibling).is_file():
                raise SystemExit(f"ripuhdev latest surface is missing {sibling}")

    index = json.loads((dist / "index.json").read_text())
    for name, info in index.get("products", {}).items():
        if info.get("version") != version:
            raise SystemExit(f"dist/index.json has stale version for {name}")


def linux_distribution_id() -> str | None:
    os_release = Path("/etc/os-release")
    if not os_release.is_file():
        return None
    for line in os_release.read_text().splitlines():
        if line.startswith("ID="):
            return line.partition("=")[2].strip().strip('"')
    return None


def warn_about_server_build_host(product: str) -> None:
    if product not in {"all", "ripuh"} or platform.system() != "Linux":
        return
    distro = linux_distribution_id()
    if distro != "ubuntu":
        print(
            "WARNING: the RIPUH server binary is being packaged on a non-Ubuntu Linux host "
            f"({distro or 'unknown'}). Host-linked GNU binaries are not guaranteed to run on "
            "older Ubuntu glibc versions. Produce official server artifacts on the supported "
            "Ubuntu baseline and run ACCEPTANCE_UBUNTU there before tagging.",
            file=sys.stderr,
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--product",
        choices=["all", "ripuh", "ripuhdev"],
        default="all",
        help="distribution product to build and verify",
    )
    parser.add_argument(
        "--skip-package",
        action="store_true",
        help="run code-quality gates without producing dist/ output",
    )
    parser.add_argument(
        "--allow-dirty",
        action="store_true",
        help="allow source changes while developing the release gate itself",
    )
    args = parser.parse_args()

    version = package_version()
    print(f"RIPUH release gate: {version}")

    if not args.allow_dirty:
        require_clean_worktree("before starting")

    lockfile = ROOT / "Cargo.lock"
    if not lockfile.is_file():
        raise SystemExit(
            "Cargo.lock is required for RIPUH releases. Run `cargo generate-lockfile`, "
            "review it, and commit it before running the 1.0 release gate."
        )

    warn_about_server_build_host(args.product)

    run(["git", "--no-pager", "diff", "--check"])
    run(["cargo", "fmt", "--all", "--", "--check"])
    run(["cargo", "clippy", "--all-targets", "--all-features", "--", "-D", "warnings"])
    run(["cargo", "build", "--release", "--all-targets"])
    run(["cargo", "test", "--all-targets"])

    # Keep syntax checking from dropping __pycache__ into the source tree.
    python_scripts = sorted(
        str(path.relative_to(ROOT)) for path in (ROOT / "scripts").glob("*.py")
    )
    if python_scripts:
        python_env = os.environ.copy()
        python_env["PYTHONPYCACHEPREFIX"] = str(ROOT / "target/release-check-pycache")
        run([sys.executable, "-m", "py_compile", *python_scripts], env=python_env)

    if platform.system() != "Windows":
        shell_scripts = [
            ROOT / "INSTALL",
            ROOT / "scripts/install",
            ROOT / "scripts/update",
            ROOT / "scripts/uninstall",
            ROOT / "scripts/build",
            ROOT / "scripts/check",
            ROOT / "scripts/acceptance_ubuntu.sh",
        ]
        for script in shell_scripts:
            run(["bash", "-n", str(script.relative_to(ROOT))])

    check_version_alignment(version)

    if not args.skip_package:
        run(
            [
                sys.executable,
                "scripts/package_release.py",
                "--skip-build",
                "--product",
                args.product,
            ]
        )
        verify_distribution(version, args.product)

    if platform.system() == "Linux":
        print(
            "NOTE: run scripts/acceptance_ubuntu.sh on a disposable Ubuntu host before release."
        )

    if not args.allow_dirty:
        require_clean_worktree("after completion")

    print("RIPUH release gate passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
