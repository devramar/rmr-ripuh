#!/usr/bin/env python3
"""Build a self-contained RIPUH distribution directory/archive from local release binaries."""
from __future__ import annotations
import argparse, hashlib, json, os, platform, shutil, subprocess, tarfile
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]

def main()->int:
    ap=argparse.ArgumentParser();ap.add_argument('--skip-build',action='store_true');ap.add_argument('--output',type=Path,default=ROOT/'dist');args=ap.parse_args()
    if not args.skip_build: subprocess.run(['cargo','build','--release','--all-targets'],cwd=ROOT,check=True)
    version=subprocess.check_output(['cargo','metadata','--no-deps','--format-version','1'],cwd=ROOT,text=True)
    meta=json.loads(version);pkg=next(p for p in meta['packages'] if p['name']=='ripuh');ver=pkg['version']
    if platform.system() != 'Linux':
        raise SystemExit('RIPUH 0.6 release packages must currently be built on Linux; cross-target packaging is not implemented yet')
    machine=platform.machine().lower();arch={'x86_64':'x64','amd64':'x64','aarch64':'arm64','arm64':'arm64'}.get(machine,machine);runtime=f'linux-{arch}'
    name=f'ripuh_{ver}_{runtime}';stage=args.output/name
    if stage.exists(): shutil.rmtree(stage)
    stage.mkdir(parents=True)
    for filename,source in [('ripuh',ROOT/'target/release/ripuh'),('ripuh-priv',ROOT/'target/release/ripuh-priv'),('INSTALL',ROOT/'INSTALL')]: shutil.copy2(source,stage/filename)
    # ripuhdev is a workstation binary, not part of the VM install payload. Publish it
    # beside the server archive so a Linux operator can copy/install it independently.
    dev_binary=args.output/f'ripuhdev_{ver}_{runtime}'
    shutil.copy2(ROOT/'target/release/ripuhdev',dev_binary)
    dev_binary.chmod(0o755)
    dev_digest=hashlib.sha256(dev_binary.read_bytes()).hexdigest()
    (Path(str(dev_binary)+'.sha256')).write_text(f'{dev_digest}  {dev_binary.name}\n')
    manifest={'schema':1,'name':'ripuh','version':ver,'runtime':runtime}
    (stage/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    archive=args.output/f'{name}.tar.gz'
    with tarfile.open(archive,'w:gz') as tf: tf.add(stage,arcname=name)
    digest=hashlib.sha256(archive.read_bytes()).hexdigest();(Path(str(archive)+'.sha256')).write_text(f'{digest}  {archive.name}\n')
    print(archive);print(dev_binary);return 0
if __name__=='__main__':raise SystemExit(main())
