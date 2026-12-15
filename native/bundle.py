"""Build the native client on its target host. Downloads happen at build time only (Python 3.12+)."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
CACHE = BUILD / "native-downloads"
MAC = sys.platform == "darwin"
HOST = (sys.platform, platform.machine())
# Official release digests, not checksums downloaded alongside an untrusted archive.
PLATFORMS = {
    ("darwin", "arm64"): (
        "aarch64_mac", "macos-arm64",
        "848feb1906c7de79de4f8391636042193fbd46eff86e26299506c4656f62c260",
        "d36b9d028b62578224aae55c102a1919ef9dc77fb404723e488456aebafa676b"),
    ("darwin", "x86_64"): (
        "x64_mac", "macos-amd64",
        "10cee6ba4cd83fd4613a3f0bb3ef9dddd68c68d5f3ccfcc7e456707c9e1eafe0",
        "bc9c3629aa76873f99049e6e2b82302856b2f99f44db8ddeaec3bb4a11d9994b"),
    ("linux", "x86_64"): (
        "x64_linux", "linux-amd64",
        "18f44fab9065217f3ba61d0eef8a7b5f3c3713aa7293001b0d4ac10ede3850f0",
        "ea30b3d25ff70632f54f57d53970c8e782d50ae5448f3328897feea1fc280460"),
    ("linux", "aarch64"): (
        "aarch64_linux", "linux-arm64",
        "52bc58323d9266538a6361a3cf8365fc1186dd9510d7f33f623681c4aabb7e72",
        "8720aed8dde8b69508fb6d4dd860db1788bf22732cd2e08c127c1e7cdff59d8e"),
}


def artifact(name: str, release: str, sha256: str) -> Path:
    target = CACHE / name
    if not target.exists():
        with tempfile.NamedTemporaryFile(dir=CACHE) as tmp:
            subprocess.run(["curl", "-qfsSL", "--proto", "=https", "--retry", "2", "--max-time", "300",
                            "https://github.com/" + release, "-o", tmp.name], check=True)
            if hashlib.file_digest(tmp, "sha256").hexdigest() != sha256:
                raise RuntimeError(f"Unverified download: {name}")
            shutil.copyfile(tmp.name, target)
    with target.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != sha256:
            raise RuntimeError(f"Incorrect cached {name}; check {target} before rebuilding")
    return target


def runtime(dest: Path) -> None:
    java, d2, jhash, dhash = PLATFORMS[HOST]
    dest.mkdir()
    for name, url, digest in [
        ("kroki.jar", "yuzutech/kroki/releases/download/v0.38.0/kroki-standalone-server-v0.38.0.jar",
         "a8c13bc0de45ba6c2491912cfbc5a107733331896ee0b84871e987c716cf4f87"),
        ("plantuml.jar", "plantuml/plantuml/releases/download/v1.2026.10/plantuml-1.2026.10.jar",
         "e9bc9e6b2eb715e8c0c929f3dcb5fc1923be13f37599b09c293c66d354e88686"),
    ]:
        shutil.copyfile(artifact(name, url, digest), dest / name)
    jre = artifact("jre.tar.gz", "adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/"
                   f"OpenJDK21U-jre_{java}_hotspot_21.0.13.1_2.tar.gz", jhash)
    engine = artifact("d2.tar.gz", f"terrastruct/d2/releases/download/v0.11.0/d2-v0.11.0-{d2}.tar.gz", dhash)
    with tempfile.TemporaryDirectory(dir=dest) as folder:
        for asset in (jre, engine):
            with tarfile.open(asset) as archive:
                archive.extractall(folder, filter="data")
        home = Path(folder) / "jdk-21.0.13.1+2-jre"
        (home / "Contents/Home" if MAC else home).rename(dest / "jre")
        (Path(folder) / "d2-v0.11.0").rename(dest / "d2")
    for binary in ("plantuml", "ditaa"):
        shutil.copy2(ROOT / "native" / binary, dest / binary)
    shutil.copy2(ROOT / "native/NOTICE.md", dest / "NOTICE.md")


def mac_metadata(contents: Path, version: str) -> None:
    attrs = {"CFBundleExecutable": "noic-desktop", "CFBundleIdentifier": "app.noic.native",
             "CFBundleName": "NOIC", "CFBundleVersion": version, "CFBundleShortVersionString": version,
             "CFBundlePackageType": "APPL", "CFBundleIconFile": "NOIC.icns", "NSHighResolutionCapable": True}
    (contents / "Info.plist").write_bytes(plistlib.dumps(attrs))
    with tempfile.TemporaryDirectory(dir=BUILD) as folder:
        icons = Path(folder) / "NOIC.iconset"
        icons.mkdir()
        for size in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                name = f"icon_{size}x{size}" + ("@2x.png" if scale == 2 else ".png")
                subprocess.run(["sips", "-Z", str(size * scale), "desktop/build/icon-mac.png", "--out", icons / name],
                               check=True, stdout=subprocess.DEVNULL)
        subprocess.run(["iconutil", "-c", "icns", icons, "-o", contents / "Resources/NOIC.icns"], check=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--resources-only", action="store_true", help="stage dependencies for cargo run and tests")
    parser.add_argument("--reuse-core", action="store_true", help="reuse the previously built Python CLI")
    args = parser.parse_args()
    os.chdir(ROOT)
    if HOST not in PLATFORMS or sys.version_info < (3, 12):
        raise SystemExit("Run on macOS or Linux (arm64/x86-64) with Python 3.12+")
    CACHE.mkdir(parents=True, exist_ok=True)
    if not args.reuse_core:
        subprocess.run(["sh", "desktop/scripts/bundle-cli.sh"], check=True)
    src = ROOT / "desktop/runtime/noic"
    if not (src / "noic").is_file():
        raise SystemExit("Missing CLI bundle. Run without --reuse-core.")
    shell = MAC and not args.resources_only
    out = BUILD / ("native-resources" if args.resources_only else "NOIC.app" if MAC else "NOIC")
    with tempfile.TemporaryDirectory(dir=BUILD) as stage:
        app = Path(stage) / out.name
        base = app / "Contents" if shell else app
        resources = app if args.resources_only else base / "Resources"
        shutil.copytree(src, resources / "core", symlinks=True)
        runtime(resources / "kroki")
        if not args.resources_only:
            target = BUILD / "native-target"
            subprocess.run(["cargo", "build", "--locked", "--release", "--manifest-path", "native/Cargo.toml",
                            "--target-dir", target], check=True)
            bin_dir = base / "MacOS" if MAC else base
            bin_dir.mkdir(exist_ok=True)
            shutil.copy2(target / "release/noic-desktop", bin_dir)
            if MAC:
                mac_metadata(base, json.loads(Path("desktop/package.json").read_text())["version"])
                subprocess.run(["codesign", "--force", "--deep", "--sign", "-", app], check=True)
                subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
            # Test the staged executable before replacing a working build, without access to a developer profile.
            with tempfile.TemporaryDirectory() as home:
                env = {"PATH": "/usr/bin:/bin", "HOME": home, "NOIC_HOME": home}
                subprocess.run([bin_dir / "noic-desktop", "--check-install"], check=True, env=env, cwd=home,
                               timeout=90)
        if out.exists():
            old = out / ("Contents/Resources" if shell else "." if args.resources_only else "Resources")
            if not (old / "kroki/NOTICE.md").exists():
                raise SystemExit(f"Refusing to replace an unrelated directory: {out}")
            out.rename(Path(stage) / "old")
        app.rename(out)
    print(out.relative_to(ROOT))


if __name__ == "__main__":
    main()
