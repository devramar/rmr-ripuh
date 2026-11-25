#!/usr/bin/env python3
"""Build independent RIPUH server and ripuhdev distribution trees."""
from __future__ import annotations

import argparse
import hashlib
import json
import platform
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def write_checksum(path: Path) -> Path:
    sidecar = Path(str(path) + ".sha256")
    sidecar.write_text(f"{sha256(path)}  {path.name}\n")
    return sidecar


def runtime_name() -> str:
    system = platform.system()
    machine = platform.machine().lower()
    arch = {
        "x86_64": "x64",
        "amd64": "x64",
        "aarch64": "arm64",
        "arm64": "arm64",
    }.get(machine, machine)
    if system == "Linux":
        return f"linux-{arch}"
    if system == "Darwin":
        return f"macos-{arch}"
    if system == "Windows":
        return f"windows-{arch}"
    raise SystemExit(f"unsupported packaging host: {system}")


def clean_directory(path: Path) -> None:
    if path.exists():
        shutil.rmtree(path)
    path.mkdir(parents=True, exist_ok=True)


def cargo_version() -> str:
    # Packaging only needs the package version. Parsing Cargo.toml keeps --skip-build useful
    # even in a staging/publishing environment that receives already-built binaries.
    with (ROOT / "Cargo.toml").open("rb") as handle:
        manifest = tomllib.load(handle)
    return str(manifest["package"]["version"])


def built_binary(name: str, runtime: str, binary_root: Path) -> Path:
    suffix = ".exe" if runtime.startswith("windows-") else ""
    return binary_root / f"{name}{suffix}"


def build_server(output: Path, version: str, runtime: str, binary_root: Path) -> dict[str, str]:
    if runtime.startswith("windows-"):
        return build_windows_server(output, version, runtime, binary_root)
    if not runtime.startswith("linux-"):
        raise SystemExit("the RIPUH server product is packageable on Linux or Windows only")

    server_dir = output / "ripuh" / version / runtime
    latest_dir = output / "ripuh" / "latest" / runtime
    clean_directory(server_dir)
    clean_directory(latest_dir)

    archive_name = f"ripuh_{version}_{runtime}.tar.gz"
    with tempfile.TemporaryDirectory(prefix="ripuh-package-") as temp:
        stage = Path(temp) / f"ripuh_{version}_{runtime}"
        stage.mkdir()
        for filename, source in [
            ("ripuh", built_binary("ripuh", runtime, binary_root)),
            ("ripuh-priv", built_binary("ripuh-priv", runtime, binary_root)),
            ("ripuh-host", built_binary("ripuh-host", runtime, binary_root)),
            ("INSTALL", ROOT / "INSTALL"),
            ("ACCEPTANCE_UBUNTU", ROOT / "scripts/acceptance_ubuntu.sh"),
            ("README.md", ROOT / "README.md"),
            ("CHANGELOG.md", ROOT / "CHANGELOG.md"),
            ("LICENSE", ROOT / "LICENSE"),
        ]:
            shutil.copy2(source, stage / filename)
        for executable in ["ripuh", "ripuh-priv", "ripuh-host", "INSTALL", "ACCEPTANCE_UBUNTU"]:
            (stage / executable).chmod(0o755)
        (stage / "manifest.json").write_text(
            json.dumps(
                {"schema": 1, "name": "ripuh", "version": version, "runtime": runtime},
                indent=2,
            )
            + "\n"
        )
        archive = server_dir / archive_name
        with tarfile.open(archive, "w:gz") as tf:
            tf.add(stage, arcname=stage.name)
    write_checksum(archive)

    latest_archive = latest_dir / f"ripuh_latest_{runtime}.tar.gz"
    shutil.copy2(archive, latest_archive)
    write_checksum(latest_archive)
    latest_manifest = {
        "schema": 1,
        "name": "ripuh",
        "version": version,
        "runtime": runtime,
        "artifact": f"latest/{runtime}/{latest_archive.name}",
    }
    (output / "ripuh" / "latest.json").write_text(json.dumps(latest_manifest, indent=2) + "\n")
    return {
        "version": version,
        "runtime": runtime,
        "artifact": str(latest_archive.relative_to(output)),
    }


def build_windows_server(output: Path, version: str, runtime: str, binary_root: Path) -> dict[str, str]:
    server_dir = output / "ripuh" / version / runtime
    latest_dir = output / "ripuh" / "latest" / runtime
    clean_directory(server_dir)
    clean_directory(latest_dir)

    archive_name = f"ripuh_{version}_{runtime}.zip"
    with tempfile.TemporaryDirectory(prefix="ripuh-package-") as temp:
        stage = Path(temp) / f"ripuh_{version}_{runtime}"
        stage.mkdir()
        for filename, source in [
            ("ripuh.exe", built_binary("ripuh", runtime, binary_root)),
            ("ripuh-host.exe", built_binary("ripuh-host", runtime, binary_root)),
            ("INSTALL.ps1", ROOT / "INSTALL.ps1"),
            ("UNINSTALL.ps1", ROOT / "UNINSTALL.ps1"),
            ("README.md", ROOT / "README.md"),
            ("CHANGELOG.md", ROOT / "CHANGELOG.md"),
            ("LICENSE", ROOT / "LICENSE"),
        ]:
            shutil.copy2(source, stage / filename)
        (stage / "manifest.json").write_text(
            json.dumps(
                {"schema": 1, "name": "ripuh", "version": version, "runtime": runtime},
                indent=2,
            )
            + "\n"
        )
        archive = server_dir / archive_name
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for path in stage.rglob("*"):
                if path.is_file():
                    zf.write(path, path.relative_to(stage.parent))
    write_checksum(archive)

    latest_archive = latest_dir / f"ripuh_latest_{runtime}.zip"
    shutil.copy2(archive, latest_archive)
    write_checksum(latest_archive)
    latest_manifest = {
        "schema": 1,
        "name": "ripuh",
        "version": version,
        "runtime": runtime,
        "artifact": f"latest/{runtime}/{latest_archive.name}",
    }
    (output / "ripuh" / "latest.json").write_text(json.dumps(latest_manifest, indent=2) + "\n")
    return {
        "version": version,
        "runtime": runtime,
        "artifact": str(latest_archive.relative_to(output)),
    }


def build_dev(output: Path, version: str, runtime: str, binary_root: Path) -> dict[str, str]:
    dev_dir = output / "ripuhdev" / version / runtime
    latest_dir = output / "ripuhdev" / "latest" / runtime
    clean_directory(dev_dir)
    clean_directory(latest_dir)

    binary = dev_dir / "ripuhdev"
    shutil.copy2(built_binary("ripuhdev", runtime, binary_root), binary)
    binary.chmod(0o755)
    write_checksum(binary)
    for script in ["install", "update", "uninstall"]:
        shutil.copy2(ROOT / "scripts" / script, dev_dir / script)
        (dev_dir / script).chmod(0o755)
    for filename in ["README.md", "CHANGELOG.md", "LICENSE"]:
        shutil.copy2(ROOT / filename, dev_dir / filename)
    manifest = {"schema": 1, "name": "ripuhdev", "version": version, "runtime": runtime}
    (dev_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")

    for item in [
        "ripuhdev",
        "install",
        "update",
        "uninstall",
        "manifest.json",
        "README.md",
        "CHANGELOG.md",
        "LICENSE",
    ]:
        shutil.copy2(dev_dir / item, latest_dir / item)
    (latest_dir / "ripuhdev").chmod(0o755)
    for script in ["install", "update", "uninstall"]:
        (latest_dir / script).chmod(0o755)
    write_checksum(latest_dir / "ripuhdev")
    latest_manifest = {**manifest, "artifact": f"latest/{runtime}/ripuhdev"}
    (output / "ripuhdev" / "latest.json").write_text(json.dumps(latest_manifest, indent=2) + "\n")
    return {
        "version": version,
        "runtime": runtime,
        "artifact": str((latest_dir / "ripuhdev").relative_to(output)),
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    parser.add_argument("--product", choices=["all", "ripuh", "ripuhdev"], default="all")
    parser.add_argument("--platform", choices=["current", "linux", "windows"], default="current")
    args = parser.parse_args()

    host = runtime_name()
    runtime = host
    target = None
    if args.platform == "windows":
        runtime = "windows-x64"
        target = "x86_64-pc-windows-msvc"
    elif args.platform == "linux" and not host.startswith("linux-"):
        raise SystemExit("Linux cross-packaging is not supported")
    binary_root = ROOT / "target" / (target or "") / "release"
    if runtime.startswith("windows-") and args.product in {"all", "ripuhdev"}:
        raise SystemExit(
            "Windows W2 packages the Windows RIPUH host product only; use --product ripuh. "
            "Windows ripuhdev distribution lifecycle is not claimed yet."
        )
    if not args.skip_build:
        command = ["cargo"]
        if target and not host.startswith("windows-"):
            command.append("xwin")
        command.extend(["build", "--release"])
        if target:
            command.extend(["--target", target])
        if args.product in {"all", "ripuh"}:
            command.extend(["--bin", "ripuh"])
            command.extend(["--bin", "ripuh-host"])
            if not runtime.startswith("windows-"):
                command.extend(["--bin", "ripuh-priv"])
        if args.product in {"all", "ripuhdev"}:
            command.extend(["--bin", "ripuhdev"])
        subprocess.run(command, cwd=ROOT, check=True)

    # Check the complete required binary set before replacing distribution directories.
    binaries = []
    if args.product in {"all", "ripuh"}:
        binaries += ["ripuh", "ripuh-host"]
        if not runtime.startswith("windows-"):
            binaries.append("ripuh-priv")
    if args.product in {"all", "ripuhdev"}:
        binaries.append("ripuhdev")
    for name in binaries:
        path = built_binary(name, runtime, binary_root)
        if not path.is_file():
            raise SystemExit(f"required binary missing: {path}")

    version = cargo_version()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    products: dict[str, dict[str, str]] = {}
    if args.product in {"all", "ripuh"}:
        products["ripuh"] = build_server(output, version, runtime, binary_root)
    if args.product in {"all", "ripuhdev"}:
        products["ripuhdev"] = build_dev(output, version, runtime, binary_root)

    # This index describes the products emitted by this invocation. Each product also
    # has its own `latest.json`, so independently publishing one tree is sufficient.
    (output / "index.json").write_text(
        json.dumps({"schema": 1, "products": products}, indent=2) + "\n"
    )

    for name, info in products.items():
        print(f"{name}: {output / info['artifact']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
