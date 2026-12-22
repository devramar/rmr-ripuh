#!/usr/bin/env python3
"""Build versioned GitHub assets; optionally upload to a new draft release."""
from __future__ import annotations
import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

import package_release as pkg
import release_check as gate

ROOT = pkg.ROOT
TARGETS = tomllib.loads((ROOT / 'scripts/release/targets.toml').read_text())
RUST = '1.96.0'


def run(*args, **kwargs):
    print('+', ' '.join(map(str, args)), flush=True)
    subprocess.run(list(map(str, args)), cwd=ROOT, check=True, **kwargs)


def capture(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def select(args, host):
    if host not in ('Linux', 'Darwin'):
        raise SystemExit('Release builder requires Linux or macOS.')
    available = [t for t in TARGETS if host == 'Darwin' or not t.startswith('macos-')]
    requested = list(TARGETS) if args.all else args.target or available
    result = {}
    for target in dict.fromkeys(requested):
        if target not in available:
            raise SystemExit(f'{target} requires a macOS build host')
        products = [p for p in TARGETS[target]['products'] if args.product in ('all', p)]
        if not products:
            if args.target:
                raise SystemExit(f'{args.product} is unavailable for {target}')
            continue
        result[target] = products
    if not result:
        raise SystemExit('No matching targets')
    return result


def prerequisites(plan, publish, setup):
    required = ['git', 'docker']  # Linux quality gate runs even for non-Linux assets.
    native = [t for t in plan if not t.startswith('linux-')]
    if native:
        required += ['cargo', 'rustup']
    if publish:
        required += ['gh']
    if platform.system() == 'Darwin' and native:
        required += ['xcrun']
    for name in required:
        if not shutil.which(name):
            raise SystemExit(f'Missing {name}; install it using your host package manager.')
    run('docker', 'info', '--format', '{{.ServerVersion}}')
    if native and setup:
        run('rustup', 'toolchain', 'install', RUST, '--profile', 'minimal')
        for t in native:
            run('rustup', 'target', 'add', '--toolchain', RUST, TARGETS[t]['triple'])
        if 'windows-x64' in native and not shutil.which('cargo-xwin'):
            run('cargo', '+' + RUST, 'install', '--locked', 'cargo-xwin')
    if native:
        run('cargo', '+' + RUST, '--version')
        installed = capture('rustup', 'target', 'list', '--installed', '--toolchain', RUST).splitlines()
        for t in native:
            if TARGETS[t]['triple'] not in installed:
                raise SystemExit(f'Missing Rust target {TARGETS[t]["triple"]}; run --setup')
    if 'windows-x64' in native:
        if not shutil.which('cargo-xwin'):
            raise SystemExit('Missing cargo-xwin; run --setup')
        run('cargo', '+' + RUST, 'xwin', '--version')
        if not shutil.which('clang-cl') or not shutil.which('lld-link'):
            raise SystemExit('Install LLVM and LLD (clang-cl and lld-link must be on PATH).')
    if any(t.startswith('macos-') for t in native):
        run('xcrun', '--sdk', 'macosx', '--show-sdk-path')
    if publish:
        run('gh', 'auth', 'status')


def linux_command(target, cache, command):
    spec = TARGETS[target]
    image = 'ripuh-release:' + RUST + '-' + target
    run('docker', 'build', '--platform', spec['platform'], '--build-arg', 'RUST_VERSION=' + RUST,
        '-t', image, '-f', ROOT / 'scripts/release/Dockerfile.linux', ROOT / 'scripts/release')
    cache.mkdir(parents=True, exist_ok=True)
    run('docker', 'run', '--rm', '--platform', spec['platform'], '--user', f'{os.getuid()}:{os.getgid()}',
        '-e', 'HOME=/tmp', '-e', 'CARGO_HOME=/cache/cargo', '-e', 'CARGO_TARGET_DIR=/cache/target',
        '-v', f'{ROOT}:/source:ro', '-v', f'{cache}:/cache', image, *command)


def binaries(target, products):
    names = []
    if 'ripuh' in products:
        names += ['ripuh', 'ripuh-host']
        if target.startswith('linux-'):
            names += ['ripuh-priv']
    if 'ripuhdev' in products:
        names += ['ripuhdev']
    return names


def compile_target(target, products, cache):
    triple = TARGETS[target]['triple']
    args = ['build', '--locked', '--release', '--target', triple]
    for name in binaries(target, products):
        args += ['--bin', name]
    if target.startswith('linux-'):
        linux_command(target, cache, ['cargo', *args])
    else:
        env = dict(os.environ, CARGO_TARGET_DIR=str(cache / 'target'))
        run('cargo', '+' + RUST, *(['xwin'] if target.startswith('windows-') else []), *args, env=env)
    return cache / 'target' / triple / 'release'


def package(target, products, version, binary_root, stage):
    assets = []
    for product in products:
        stem = f'{product}_{version}_{target}'
        suffix = '.zip' if target.startswith('windows-') else '.tar.gz'
        dest = stage / (stem + suffix)
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            if product == 'ripuh':
                pkg.build_server(tmp, version, target, binary_root)
                shutil.copy2(tmp / product / version / target / dest.name, dest)
            else:
                if target.startswith('windows-'):
                    folder = tmp / stem
                    folder.mkdir()
                    shutil.copy2(binary_root / 'ripuhdev.exe', folder)
                    for name in ('README.md', 'CHANGELOG.md', 'LICENSE'):
                        shutil.copy2(ROOT / name, folder)
                    (folder / 'manifest.json').write_text(json.dumps(dict(schema=1, name=product, version=version, runtime=target)))
                    with zipfile.ZipFile(dest, 'w', zipfile.ZIP_DEFLATED) as z:
                        for path in sorted(folder.iterdir()):
                            z.write(path, f'{stem}/{path.name}')
                else:
                    pkg.build_dev(tmp, version, target, binary_root)
                    folder = tmp / product / version / target
                    with tarfile.open(dest, 'w:gz') as tar:
                        tar.add(folder, arcname=stem)
        required = set(binaries(target, [product]))
        if suffix == '.zip':
            required = {n + '.exe' for n in required}
            with zipfile.ZipFile(dest) as z:
                if z.testzip() is not None:
                    raise SystemExit(f'Corrupt ZIP: {dest}')
                names = {Path(n).name for n in z.namelist()}
                manifest = json.loads(z.read(f'{stem}/manifest.json'))
        else:
            with tarfile.open(dest, 'r:gz') as tar:
                names = {Path(n.name).name for n in tar.getmembers() if n.isfile()}
                manifest = json.load(tar.extractfile(f'{stem}/manifest.json'))
                for member in tar.getmembers():
                    if member.isfile():
                        with tar.extractfile(member) as stream:
                            while stream.read(1024 * 1024):
                                pass
        if not required <= names or any(manifest.get(k) != v for k,v in dict(name=product, version=version, runtime=target).items()):
            raise SystemExit(f'Invalid archive: {dest}')
        pkg.write_checksum(dest)
        assets.append(dict(file=dest.name, product=product, runtime=target, sha256=pkg.sha256(dest), status='experimental' if target.startswith(('windows-', 'macos-')) or target == 'linux-arm64' else 'native-acceptance-required'))
    return assets


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--target', action='append', choices=TARGETS)
    parser.add_argument('--product', choices=['all','ripuh','ripuhdev'], default='all')
    parser.add_argument('--version', help='Assert the version already in Cargo.toml')
    parser.add_argument('--all', action='store_true', help='Require all applicable targets, including macOS')
    parser.add_argument('--check', action='store_true', help='Check prerequisites only')
    parser.add_argument('--setup', action='store_true', help='Install Rust toolchain/targets and cargo-xwin; check only')
    parser.add_argument('--publish', action='store_true', help='Create a new draft prerelease after building')
    args = parser.parse_args()
    if args.all and args.target or args.publish and (args.check or args.setup):
        parser.error('Conflicting options')
    plan = select(args, platform.system())
    version = pkg.cargo_version()
    if args.version and args.version != version:
        parser.error('--version must match Cargo.toml; update and commit the release version first')
    print(json.dumps(plan, indent=2))
    prerequisites(plan, args.publish, args.setup)
    if args.check or args.setup:
        return
    gate.require_clean_worktree('before building')
    run('git', 'ls-files', '--error-unmatch', 'Cargo.lock')
    if not (ROOT / 'Cargo.lock').is_file():
        raise SystemExit('Generate and commit Cargo.lock before building')
    gate.check_version_alignment(version)
    commit = capture('git', 'rev-parse', 'HEAD')
    base = ROOT / 'dist/github'
    base.mkdir(parents=True, exist_ok=True)
    final = base / ('v' + version)
    if final.exists():
        raise SystemExit(f'Release already exists: {final}')
    cache = ROOT / 'target/github-release'
    native_linux = 'linux-arm64' if platform.machine().lower() in ('arm64','aarch64') else 'linux-x64'
    run('git', 'diff', '--check', 'HEAD')
    linux_command(native_linux, cache / native_linux, ['sh', '-ec', 'cargo clippy --locked --all-targets --all-features -- -D warnings && cargo test --locked --all-targets'])
    with tempfile.TemporaryDirectory(prefix='.building-', dir=base) as temp:
        stage = Path(temp) / 'assets'
        stage.mkdir()
        assets = []
        for target, products in plan.items():
            root = compile_target(target, products, cache / target)
            assets.extend(package(target, products, version, root, stage))
        (stage / 'release.json').write_text(json.dumps(dict(schema=1, version=version, commit=commit, rust=RUST, assets=assets), indent=2) + '\n')
        (stage / 'RELEASE_NOTES.md').write_text(f'# RIPUH {version}\n\nSource: `{commit}`\n\nDevelopment prerelease. Cross-builds do not establish native operational acceptance. Windows and macOS assets are experimental. Linux ARM64 requires native validation.\n\nSee the packaged CHANGELOG.md for changes.\n')
        (stage / 'SHA256SUMS').write_text(''.join(f'{pkg.sha256(p)}  {p.name}\n' for p in sorted(stage.iterdir()) if not p.name.endswith('.sha256')))
        gate.require_clean_worktree('after building')
        if capture('git', 'rev-parse', 'HEAD') != commit or final.exists():
            raise SystemExit('Source or destination changed during build')
        stage.rename(final)
    print(f'Release assets: {final}')
    if args.publish:
        tag = 'v' + version
        # Require a remote tag at the exact source commit; never create or move tags.
        remote = capture('git', 'ls-remote', 'origin', f'refs/tags/{tag}', f'refs/tags/{tag}^{{}}')
        refs = dict(line.split()[::-1] for line in remote.splitlines())
        if refs.get(f'refs/tags/{tag}^{{}}', refs.get(f'refs/tags/{tag}')) != commit:
            raise SystemExit('Push a matching release tag to origin before publishing; local assets retained.')
        run('gh', 'release', 'create', tag, '--repo', capture('git', 'remote', 'get-url', 'origin'), '--verify-tag', '--draft', '--prerelease', '--title', f'RIPUH {version}', '--notes-file', final / 'RELEASE_NOTES.md', *sorted(final.iterdir()))


if __name__ == '__main__':
    try:
        main()
    except (subprocess.CalledProcessError, OSError) as exc:
        sys.exit(f'Release failed: {exc}')
