"""Sign NOIC from the inside out. Only the dedicated distribution step receives Apple credentials."""
from __future__ import annotations

import argparse
import base64
import binascii
from contextlib import contextmanager
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import secrets
import subprocess
import tempfile
from typing import NamedTuple

INPUTS = ("MAC_CSC_LINK", "MAC_CSC_KEY_PASSWORD", "APPLE_API_KEY_CONTENT", "APPLE_API_KEY_ID", "APPLE_API_ISSUER")
SHELL = Path("Contents/MacOS/noic-desktop")
JAVA = Path("Contents/Resources/kroki/jre/bin/java")
RIGHTS = Path(__file__).with_name("java.plist")
MINIMUM = "13.0"


class Identity(NamedTuple):
    fingerprint: str
    team: str
    keychain: Path


def use_developer_id(env: dict, *, required: bool) -> bool:
    present = [bool(env.get(k, "").strip()) for k in INPUTS]
    if all(present):
        return True
    if any(present) or required:
        raise ValueError("Apple signing inputs are incomplete. Refusing to downgrade a signed release.")
    return False


def run(tool: str, *args, timeout=120, details=False) -> bytes:
    # In particular, never stringify CalledProcessError: security arguments may include an import password.
    env = {k: os.environ[k] for k in ("HOME", "TMPDIR") if k in os.environ}
    env["PATH"] = "/usr/bin:/bin:/usr/sbin:/sbin"
    env["LC_ALL"] = "C"
    try:
        result = subprocess.run([tool, *args], env=env, capture_output=True, check=True, timeout=timeout)
    except (OSError, subprocess.SubprocessError):
        raise RuntimeError(f"{tool} failed or timed out during macOS distribution") from None
    return result.stdout + result.stderr if details else result.stdout


def is_mach_o(header: bytes) -> bool:
    if len(header) < 8:
        return False
    for order in ("little", "big"):
        magic = int.from_bytes(header[:4], order)
        if magic in (0xFEEDFACE, 0xFEEDFACF):
            return True
        # Java class files have the same first four bytes as a universal binary.
        if magic in (0xCAFEBABE, 0xCAFEBABF) and 0 < int.from_bytes(header[4:8], order) <= 32:
            return True
    return False


def binaries(app: Path) -> list[Path]:
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    if (info.get("CFBundleExecutable") != SHELL.name or info.get("CFBundleIdentifier") != "app.noic.native"
            or info.get("LSMinimumSystemVersion") != MINIMUM):
        raise ValueError("Unexpected application metadata or minimum system version")
    root = app.resolve(strict=True)
    result = []
    for file in sorted(app.rglob("*")):
        if file.is_symlink():
            if not file.resolve(strict=True).is_relative_to(root):
                raise ValueError("Bundle link escapes the application")
        elif file.is_file():
            with file.open("rb") as stream:
                if is_mach_o(stream.read(8)):
                    result.append(file)
    required = [SHELL, JAVA, Path("Contents/Resources/core/noic"), Path("Contents/Resources/kroki/d2/bin/d2")]
    if not all(app / part in result for part in required):
        raise ValueError("Missing Mach-O executable in the app")
    return result


def sign_tree(app: Path, identity: Identity | None) -> None:
    common = (["--timestamp", "--keychain", identity.keychain, "--sign", identity.fingerprint]
              if identity else ["--timestamp=none", "--sign", "-"])
    for binary in binaries(app):
        if binary == app / SHELL:
            continue
        # Without a Team ID the preview's Python and Java launchers cannot validate their private libraries.
        options = ["--options", "runtime"] if identity else []
        if identity and binary == app / JAVA:
            options.extend(["--entitlements", RIGHTS])
        run("codesign", "--force", *common, *options, binary)
    # The outer signature seals the already signed nested resources and the main executable.
    run("codesign", "--force", *common, "--options", "runtime", app)


def verify_tree(app: Path, *, developer: bool, team: str | None = None, arch="arm64") -> int:
    run("codesign", "--verify", "--deep", "--strict", app)
    code = binaries(app)
    for binary in code:
        run("lipo", binary, "-verify_arch", arch)
        run("codesign", "--verify", "--strict", binary)
        detail = run("codesign", "--display", "--verbose=4", binary, details=True).decode(errors="replace")
        if developer:
            match = re.search(r"^TeamIdentifier=([A-Z0-9]{10})$", detail, re.M)
            if not match or "Authority=Developer ID Application:" not in detail:
                raise ValueError("Expected a Developer ID Application signature")
            team = team or match[1]
            if team != match[1]:
                raise ValueError("Mismatched signing teams in NOIC.app")
        elif "Signature=adhoc" not in detail:
            raise ValueError("Unexpected preview signing identity")
        if (developer or binary == app / SHELL) and not re.search(r"flags=.*\([^)]*runtime", detail):
            raise ValueError("Missing hardened runtime")
        entitlements = run("codesign", "--display", "--entitlements", "-", binary)
        expected = plistlib.loads(RIGHTS.read_bytes()) if developer and binary == app / JAVA else {}
        if (plistlib.loads(entitlements) if entitlements.strip() else {}) != expected:
            raise ValueError("Unexpected app or helper entitlements")
    return len(code)


def assess(app: Path) -> None:
    run("xcrun", "stapler", "validate", app)
    if b"source=Notarized Developer ID" not in run("spctl", "--assess", "--type", "execute", "-vv", app, details=True):
        raise RuntimeError("Gatekeeper did not confirm notarization")


def notarize(app: Path, folder: Path, key: Path, key_id: str, issuer: str) -> None:
    zip_file = folder / "submission.zip"
    run("ditto", "-c", "-k", "--keepParent", app, zip_file, timeout=300)
    result = run("xcrun", "notarytool", "submit", zip_file, "--key", key, "--key-id", key_id, "--issuer", issuer,
                 "--wait", "--timeout", "25m", "--output-format", "json", timeout=1650)
    if json.loads(result).get("status") != "Accepted":
        raise RuntimeError("Apple notarization was not accepted")
    run("xcrun", "stapler", "staple", app)
    assess(app)


@contextmanager
def signing_keychain(folder: Path, cert: Path, password: str):
    keychain = folder / "noic.keychain-db"
    unlock = secrets.token_urlsafe(40)
    run("security", "create-keychain", "-p", unlock, keychain)
    try:
        run("security", "set-keychain-settings", "-lut", "3600", keychain)
        run("security", "unlock-keychain", "-p", unlock, keychain)
        run("security", "import", cert, "-k", keychain, "-P", password, "-T", "/usr/bin/codesign")
        run("security", "set-key-partition-list", "-S", "apple-tool:,apple:", "-s", "-k", unlock, keychain)
        info = run("security", "find-identity", "-v", "-p", "codesigning", keychain)
        valid = re.findall(rb'([0-9A-F]{40}) "Developer ID Application: [^"\r\n]+ \(([A-Z0-9]{10})\)"', info)
        if len(valid) != 1:
            raise ValueError("Exactly one valid Developer ID Application identity is required")
        fingerprint, team = valid[0]
        yield Identity(fingerprint.decode(), team.decode(), keychain)
    finally:
        run("security", "delete-keychain", keychain)


def distribute(app: Path, env: dict, *, required: bool) -> bool:
    if not use_developer_id(env, required=required):
        return False
    try:
        cert_bytes = base64.b64decode("".join(env["MAC_CSC_LINK"].split()), validate=True)
    except (ValueError, binascii.Error):
        raise ValueError("Expected a base64 PKCS#12 file for signing") from None
    with tempfile.TemporaryDirectory(prefix="noic-sign-") as private:
        folder = Path(private)
        cert = folder / "identity.p12"
        key = folder / "key.p8"
        cert.write_bytes(cert_bytes)
        cert.chmod(0o600)
        key.write_text(env["APPLE_API_KEY_CONTENT"], encoding="utf-8")
        key.chmod(0o600)
        with signing_keychain(folder, cert, env["MAC_CSC_KEY_PASSWORD"]) as identity:
            sign_tree(app, identity)
            verify_tree(app, developer=True, team=identity.team)
        cert.unlink()
        notarize(app, folder, key, env["APPLE_API_KEY_ID"], env["APPLE_API_ISSUER"])
    return True


def verify_archive_app(app: Path, *, notarized: bool) -> dict:
    total = verify_tree(app, developer=notarized)
    if notarized:
        assess(app)
    return {"identity": "Developer ID Application" if notarized else "ad-hoc",
            "notarized": notarized, "gatekeeper": "accepted" if notarized else "not assessed",
            "hardened": "all" if notarized else "shell", "arm64": total, "minimumOS": MINIMUM}


def main() -> None:
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("action", choices=["preview", "distribute", "verify"])
    cli.add_argument("app", type=Path)
    cli.add_argument("--notarized", choices=["true", "false"], default="false")
    cli.add_argument("--proof", type=Path)
    args = cli.parse_args()
    if args.action == "preview":
        sign_tree(args.app, None)
        verify_tree(args.app, developer=False, arch=platform.machine())
    elif args.action == "distribute":
        policy = os.environ.get("NOIC_REQUIRE_NOTARIZATION", "").lower()
        if policy not in ("", "true", "false"):
            raise ValueError("NOIC_REQUIRE_NOTARIZATION must be true or false")
        signed = distribute(args.app, os.environ, required=policy == "true")
        with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as out:
            print("notarized=" + str(signed).lower(), file=out)
    else:
        proof = verify_archive_app(args.app, notarized=args.notarized == "true")
        if args.proof:
            args.proof.write_text(json.dumps(proof), encoding="utf-8")
        print(f"Verified {proof['arm64']} Apple Silicon binaries ({proof['identity']}).")


if __name__ == "__main__":
    main()
