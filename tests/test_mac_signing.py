"""Exercise the release policy and command ordering offline, without loading a key or running an Apple tool."""
import importlib.util
import json
from pathlib import Path
import plistlib

import pytest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("mac_signing", ROOT / "native/macos/signing.py")
sign = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sign)


def bundle(tmp_path):
    app = tmp_path / "安装 包/NOIC.app"
    contents = app / "Contents"
    contents.mkdir(parents=True)
    metadata = {"CFBundleIdentifier": "app.noic.native", "CFBundleExecutable": "noic-desktop",
                "LSMinimumSystemVersion": "13.0"}
    (contents / "Info.plist").write_bytes(plistlib.dumps(metadata))
    for name in ("MacOS/noic-desktop", "Resources/core/noic", "Resources/core/_internal/libpython.dylib",
                 "Resources/kroki/d2/bin/d2", "Resources/kroki/jre/bin/java", "Resources/kroki/jre/lib/libjava.dylib"):
        exe = contents / name
        exe.parent.mkdir(parents=True, exist_ok=True)
        exe.write_bytes(b"\xcf\xfa\xed\xfe" + bytes(256))
    (contents / "Resources/file.class").write_bytes(b"\xca\xfe\xba\xbe\x00\x00\x00\x34")
    return app


def test_only_complete_signing_inputs_or_an_explicit_preview_can_continue():
    assert not sign.use_developer_id({}, required=False)
    with pytest.raises(ValueError):
        sign.use_developer_id({}, required=True)
    present = dict.fromkeys(sign.INPUTS, "provided")
    assert len(present) == 5 and sign.use_developer_id(present, required=False)
    for key in present:
        with pytest.raises(ValueError):
            sign.use_developer_id({**present, key: ""}, required=False)


def test_only_code_inside_the_bundle_is_considered(tmp_path):
    app = bundle(tmp_path)
    code = sign.binaries(app)
    assert len(code) == 6 and all(p.suffix != ".class" for p in code)
    target = tmp_path / "elsewhere"
    target.write_bytes(b"\xcf\xfa\xed\xfe")
    (app / "Contents/Resources/link").symlink_to(target)
    with pytest.raises(ValueError):
        sign.binaries(app)


@pytest.mark.parametrize("developer", [False, True])
def test_sign_inside_out_and_leave_jit_off_the_shell_and_core(tmp_path, monkeypatch, developer):
    app = bundle(tmp_path)
    calls = []
    monkeypatch.setattr(sign, "run", lambda *args, **kw: calls.append(list(map(str, args))) or b"")
    identity = sign.Identity("A" * 40, "A" * 10, tmp_path / "test.keychain") if developer else None
    sign.sign_tree(app, identity)
    signed = [cmd for cmd in calls if "--sign" in cmd]
    assert len(signed) == 6 and signed[-1][-1] == str(app)
    assert {Path(cmd[-1]).name for cmd in signed} == {
        "NOIC.app", "noic", "libpython.dylib", "java", "libjava.dylib", "d2"}
    for cmd in signed:
        assert "--deep" not in cmd
        assert ("--timestamp" in cmd) == developer
        assert ("--keychain" in cmd) == developer
        if developer or cmd[-1] == str(app):
            assert cmd[cmd.index("--options") + 1] == "runtime"
        if "--entitlements" in cmd:
            assert cmd[-1].endswith("/jre/bin/java")
            rights = plistlib.loads(Path(cmd[cmd.index("--entitlements") + 1]).read_bytes())
            assert rights == {"com.apple.security.cs.allow-jit": True,
                              "com.apple.security.cs.allow-unsigned-executable-memory": True}
    if developer:
        assert sum("--entitlements" in cmd for cmd in signed) == 1


def test_tool_errors_and_timeouts_never_include_argv_or_output(monkeypatch):
    def fail(*args, **kwargs):
        raise sign.subprocess.CalledProcessError(5, ["security", "private"], stderr=b"private output")

    monkeypatch.setattr(sign.subprocess, "run", fail)
    with pytest.raises(RuntimeError) as exc:
        sign.run("security", "import", "private")
    assert "private" not in str(exc.value) and exc.value.__suppress_context__


def test_rejected_notarization_never_staples_or_returns_success(tmp_path, monkeypatch):
    calls = []

    def run(*args, **kwargs):
        calls.append(args)
        return json.dumps({"status": "Invalid", "message": "/private/output"}).encode()

    monkeypatch.setattr(sign, "run", run)
    with pytest.raises(RuntimeError, match="not accepted") as exc:
        sign.notarize(bundle(tmp_path), tmp_path, tmp_path / "key.p8", "", "")
    assert "private" not in str(exc.value)
    assert any("notarytool" in cmd and "--wait" in cmd for cmd in calls)
    assert not any("stapler" in cmd for cmd in calls)


def test_accepted_submission_is_stapled_then_assessed(tmp_path, monkeypatch):
    calls = []

    def run(*args, **kwargs):
        calls.append(args)
        if "notarytool" in args:
            return json.dumps({"status": "Accepted"}).encode()
        return b"source=Notarized Developer ID"

    monkeypatch.setattr(sign, "run", run)
    app = bundle(tmp_path)
    sign.notarize(app, tmp_path, tmp_path / "key.p8", "", "")
    assert [(cmd[1], cmd[2]) for cmd in calls if cmd[0] == "xcrun"] == [
        ("notarytool", "submit"), ("stapler", "staple"), ("stapler", "validate")]
    assert calls[-1][0] == "spctl" and calls[-1][-1] == app


def test_temporary_keychain_is_removed_even_if_distribution_stops(tmp_path, monkeypatch):
    steps = []

    def run(tool, operation, *args, **kw):
        steps.append((tool, operation))
        if operation == "find-identity":
            return b'1) ' + b'A' * 40 + b' "Developer ID Application: Example (EXAMPLE123)"\n'
        return b""

    monkeypatch.setattr(sign, "run", run)
    with pytest.raises(RuntimeError, match="interrupt"):
        with sign.signing_keychain(tmp_path, tmp_path / "certificate.p12", "") as identity:
            assert identity.team == "EXAMPLE123"
            raise RuntimeError("interrupt")
    assert steps[0] == ("security", "create-keychain")
    assert steps[-1] == ("security", "delete-keychain")


def test_no_apple_configuration_does_not_submit_a_preview(tmp_path, monkeypatch):
    monkeypatch.setattr(sign, "run", lambda *a, **k: pytest.fail("a preview tried to use Apple services"))
    assert sign.distribute(bundle(tmp_path), {}, required=False) is False
    with pytest.raises(ValueError):
        sign.distribute(tmp_path, {}, required=True)


@pytest.mark.parametrize("mismatch", [None, "team", "entitlements", "runtime"])
def test_verify_every_binary_before_calling_the_archive_signed(tmp_path, monkeypatch, mismatch):
    app = bundle(tmp_path)
    checked = []

    def run(tool, *args, **_kw):
        path = args[-1]
        if tool == "lipo":
            checked.append(args[0])
            assert path == "arm64"
        elif tool == "codesign" and "--entitlements" in args:
            if path == app / sign.JAVA:
                return sign.RIGHTS.read_bytes()
            if mismatch == "entitlements" and path.name == "libjava.dylib":
                return plistlib.dumps({"com.apple.security.get-task-allow": True})
        elif tool == "codesign" and "--verbose=4" in args:
            team = "OTHERID000" if mismatch == "team" and path.name == "noic" else "EXAMPLE123"
            flags = "0x0(none)" if mismatch == "runtime" else "0x10000(runtime)"
            return f"flags={flags}\nAuthority=Developer ID Application: Example\nTeamIdentifier={team}\n".encode()
        return b""

    monkeypatch.setattr(sign, "run", run)
    if mismatch:
        with pytest.raises(ValueError):
            sign.verify_tree(app, developer=True)
    else:
        assert sign.verify_tree(app, developer=True) == 6
        assert sorted(checked) == sign.binaries(app)
