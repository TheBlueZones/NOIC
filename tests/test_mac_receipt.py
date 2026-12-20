"""Downloadable build checks must account for every case and exclude runner output."""
import importlib.util
import json
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("mac_receipt", ROOT / "native/macos/receipt.py")
receipt = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(receipt)

MARKER = "test_repository_marker_uses_the_filesystems_case_rules"
RENAME = "test_undo_keeps_a_file_renamed_only_in_case_where_the_work_tree_ignores_case"


def junit(tmp_path, *, skipped=0, tests=3, marker=MARKER, status=""):
    xml = tmp_path / "cases.xml"
    xml.write_text(f"""<testsuites><testsuite name="pytest" failures="0" errors="0" skipped="{skipped}" tests="{tests}">
    <testcase classname="tests.test_snapshots" name="{RENAME}">{status}</testcase>
    <testcase classname="tests.test_snapshot_repositories" name="{marker}" />
    <testcase classname="tests.test_example" name="test_click[private-fixture]">
      <system-out>/Users/private/path</system-out>
    </testcase>
    </testsuite></testsuites>""")
    return xml


def test_mac_results_name_both_filesystem_checks_without_printing_parameters_or_logs(tmp_path):
    result = receipt.python_results(junit(tmp_path))
    public = json.dumps(result)
    assert result["passed"] == 3 and result["skipped"] == 0
    assert MARKER in public and RENAME in public and "test_click" in public
    assert "private" not in public and str(tmp_path) not in public


@pytest.mark.parametrize("change", [
    {"status": '<skipped message="private reason" />', "skipped": 1},
    {"status": "<failure>private response</failure>"},
    {"tests": 4},
    {"marker": "test_other"},
    {"marker": "malformed/private"},
])
def test_missing_skipped_or_failed_cases_cannot_appear_as_passed(tmp_path, change):
    with pytest.raises(ValueError) as exc:
        receipt.python_results(junit(tmp_path, **change))
    assert "private" not in str(exc.value)


def rust(tmp_path, name, lines, counts):
    log = tmp_path / name
    log.write_text(f"running 2 tests\n{lines}\ntest result: ok. {counts}; 0 measured; 0 filtered out; finished in 1s\n")
    return log


def test_packaged_cases_must_be_the_ones_that_were_deferred(tmp_path):
    first = rust(tmp_path, "unit", "test tools::unit ... ok\ntest app::service ... ignored, needs private files",
                 "1 passed; 0 failed; 1 ignored")
    packed = rust(tmp_path, "packed", "test app::service ... ok", "1 passed; 0 failed; 0 ignored")
    result = receipt.native_results(first, packed)
    assert result["passed"] == 2 and result["skipped"] == 0
    assert result["packaged"] == ["app::service"] and "private" not in json.dumps(result)
    for bad in ["test tools::unit ... ok", "test app::service ... ignored", "test app::service ... FAILED",
                "test app::service ... ok\ntest app::service ... ok", "test app::service ... ok\n"]:
        packed = rust(tmp_path, "packed", bad, "1 passed; 0 failed; 0 ignored")
        if bad.endswith("\n"):
            packed.write_text("test app::service ... ok\n")
        with pytest.raises(ValueError):
            receipt.native_results(first, packed)


SAFARI = {"browser": "Safari", "version": "26.1", "checks": ["landing", "input", "clear"]}


def gui_results(tmp_path):
    (tmp_path / "noic-safari.json").write_text(json.dumps(SAFARI))
    (tmp_path / "noic-window.txt").write_text(
        "private log\nbundled terminal → native → terminal: same session, both directions OK\n"
        "AppKit accessibility: composer, open search, search field, close search, return OK\n"
        "AppKit accessibility: reply status and value OK\n"
        "AppKit accessibility: quote, focused reply, remove OK\n"
        "AppKit text input: preedit, Chinese commit, no send OK\n" + "".join(
            f"{theme}: working copies, split, canvas, code, composer and replay OK\n"
            f"{theme}: chat, diagrams, archive/restore, editor, staging and commit dialog OK\n"
            for theme in ("dark", "light")), encoding="utf-8")
    (tmp_path / "noic-multiwindow.txt").write_text("".join(
        f"{theme}: 6 writers, 1 autosave, 5 conflicts reviewed, 6 complete copies, 1 fresh reader, "
        "copy previewed and restored with exact attachment, storage verified, 0 messages\n"
        for theme in ("dark", "light")), encoding="utf-8")
    (tmp_path / "noic-paste.txt").write_text("Private AppKit pasteboard\n" + "".join(
        f"{theme}: 2 sends, 3 exact image parts, file, table, remove, preview and reopen OK\n"
        for theme in ("dark", "light")), encoding="utf-8")
    build = tmp_path / "build"
    build.mkdir()
    for theme in ("dark", "light"):
        for view in ("home chat studio editor git confirm reply split canvas renamed code replay annotations compose "
                     "paste paste-zoom photo paste-mixed paste-first paste-reopen copy storage").split():
            header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x03\x20\x00\x00\x02\x12"
            (build / f"native-{theme}-{view}.png").write_bytes(header + b"private image contents")


def make_candidate(tmp_path, monkeypatch):
    monkeypatch.setenv("GITHUB_SHA", "a" * 40)
    monkeypatch.setenv("GITHUB_RUN_ID", "1729")
    monkeypatch.setenv("RUNNER_TEMP", str(tmp_path))
    monkeypatch.setenv("GITHUB_STEP_SUMMARY", str(tmp_path / "summary.md"))
    monkeypatch.setattr(receipt.platform, "mac_ver", lambda: ("15.7.1", (), "arm64"))
    monkeypatch.setattr(receipt.platform, "machine", lambda: "arm64")
    monkeypatch.setattr(receipt, "PACKAGED_CHECKS", {"app::service"})
    junit(tmp_path).rename(tmp_path / "noic-pytest.xml")
    rust(tmp_path, "noic-cargo.txt", "test unit ... ok\ntest app::service ... ignored, needs service",
         "1 passed; 0 failed; 1 ignored")
    rust(tmp_path, "noic-bundle.txt", "test app::service ... ok", "1 passed; 0 failed; 0 ignored")
    package = tmp_path / "NOIC-0.3.1-macos-arm64.zip"
    gui_results(tmp_path)
    package.write_bytes(b"example archive")
    receipt.collect(package)
    return package


def test_candidate_matches_the_run_and_binary(tmp_path, monkeypatch):
    package = make_candidate(tmp_path, monkeypatch)
    report = receipt.verify(package)
    assert report["macOS"] == "15.7.1" and report["architecture"] == "arm64"
    assert report["run"] == "1729" and report["commit"] == "a" * 40
    assert report["python"]["passed"] == 3 and report["rust"]["passed"] == 2
    assert report["safari"] == SAFARI
    assert report["desktop"]["terminalHandoff"] == "bidirectional"
    assert report["desktop"]["terminalClient"] == "bundled"
    assert report["desktop"]["appkitTextInput"] == ["preedit", "chineseCommit", "returnDidNotSend"]
    assert report["desktop"]["appkitAccessibility"] == [
        "composer", "openSearch", "searchField", "closeSearch", "returnToComposer", "replyStatus",
        "quote", "replyFocus", "removeQuote"]
    for theme in ("dark", "light"):
        assert report["desktop"][theme]["captures"] == 22
        assert report["desktop"][theme]["drafts"] == {
            "writers": 6, "autosaved": 1, "reviewed": 5, "copies": 6, "reopened": True,
            "previewed": 6, "restoredAttachment": True, "messages": 0}
        assert "storage" in report["desktop"][theme]["checks"]
        assert report["desktop"][theme]["pasteboard"] == "AppKit (isolated)"
        assert report["desktop"][theme]["exactImages"] == 3
    assert "private" not in json.dumps(report) and "notarized" not in report
    for key, replacement in [("GITHUB_SHA", "b" * 40), ("GITHUB_RUN_ID", "999")]:
        with monkeypatch.context() as patch:
            patch.setenv(key, replacement)
            with pytest.raises(ValueError):
                receipt.verify(package)
    package.write_bytes(b"a different zip")
    with pytest.raises(ValueError):
        receipt.verify(package)


@pytest.mark.parametrize("evidence", [None, {"version": ""}, {"browser": "WebKit"}, {"checks": ["landing"]},
                                      {"version": "unexpected details"}, {"extra": "private"}])
def test_safari_evidence_must_be_complete_and_only_contain_public_checks(tmp_path, monkeypatch, evidence):
    package = make_candidate(tmp_path, monkeypatch)
    data = receipt.verify(package)
    report = package.with_suffix(".checks.json")
    data["safari"] = SAFARI | evidence if evidence is not None else None
    report.write_text(json.dumps(data))
    (tmp_path / "noic-safari.json").write_text(json.dumps(data["safari"]))
    with pytest.raises(ValueError, match="Safari"):
        receipt.verify(package)
    with pytest.raises(ValueError, match="Safari"):
        receipt.collect(package)


def test_missing_packaged_integration_case_fails_even_when_cargo_exits_zero(tmp_path, monkeypatch):
    package = make_candidate(tmp_path, monkeypatch)
    monkeypatch.setattr(receipt, "PACKAGED_CHECKS", {"app::service", "app::gallery"})
    with pytest.raises(ValueError):
        receipt.collect(package)


def signature(signed):
    return {"identity": "Developer ID Application" if signed else "ad-hoc", "notarized": signed,
            "gatekeeper": "accepted" if signed else "not assessed", "hardened": "all" if signed else "shell",
            "arm64": 129, "minimumOS": "13.0"}


@pytest.mark.parametrize("signed", [True, False])
def test_final_record_uses_the_verified_release_archive(tmp_path, monkeypatch, signed):
    candidate = make_candidate(tmp_path, monkeypatch)
    release = tmp_path / "release" / candidate.name
    release.parent.mkdir()
    release.write_bytes(b"stapled" if signed else candidate.read_bytes())
    proof = signature(signed)
    sample = {"windowMs": 468, "serviceMs": 720, "appRssKiB": 86400, "serviceRssKiB": 42000}
    window = {"appKit": True, "webKit": True, "version": "0.3.1", "profile": "empty",
              "samples": [sample, {**sample, "windowMs": 400}, {**sample, "windowMs": 450}]}
    receipt.finalize(candidate, release, proof, window)
    data = receipt.verify(release)
    assert data["window"] == window
    for samples in [None, [], [sample] * 2, [sample] * 4, [{**sample, "appRssKiB": True}] * 3,
                    [{**sample, "serviceMs": -1}] * 3, [{**sample, "private": "/path"}] * 3,
                    [{**sample, "serviceRssKiB": 0}] * 3, [sample, sample, None]]:
        invalid = {**window, "samples": samples}
        with pytest.raises(ValueError):
            receipt.finalize(candidate, release, proof, invalid)
        report = release.with_suffix(".checks.json")
        report.write_text(json.dumps({**data, "window": invalid}))
        with pytest.raises(ValueError):
            receipt.verify(release)
        report.write_text(json.dumps(data))
    for wrong in [{**window, "appKit": False}, {**window, "webKit": False}, {**window, "version": "0.1.0"}]:
        with pytest.raises(ValueError):
            receipt.finalize(candidate, release, proof, wrong)
    assert data["signature"] == proof
    assert data["sha256"] == receipt.digest(release) and data["candidate"] == receipt.digest(candidate)
    assert data["commit"] == "a" * 40 and data["rust"]["passed"] == 2
    assert data["sha256"] + "  " + release.name + "\n" == Path(str(release) + ".sha256").read_text()
    for invalid in [signature(not signed), {**proof, "arm64": 0}, {**proof, "private": "path"},
                    {**proof, "gatekeeper": "rejected"}, {**proof, "notarized": "false"}]:
        with pytest.raises(ValueError):
            receipt.finalize(candidate, release, invalid, window)
    changed = data["sha256"] if signed else "a" * 64
    for patch in ({"candidate": None}, {"candidate": "invalid"}, {"candidate": changed}, {"signature": None},
                  {"signature": signature(not signed)}, {"signature": {**proof, "minimumOS": "12.0"}},
                  {"signature": {**proof, "arm64": True}}, {"signature": {**proof, "gatekeeper": "rejected"}}):
        report.write_text(json.dumps({**data, **patch}))
        with pytest.raises(ValueError):
            receipt.verify(release)
    report.write_text(json.dumps(data))
    candidate.write_bytes(b"unrelated")
    with pytest.raises(ValueError):
        receipt.finalize(candidate, release, proof, window)


def test_failure_annotations_preserve_source_locations_and_drop_runner_paths_and_text(tmp_path):
    (tmp_path / "noic-bundle.txt").write_text(
        "test api::tests::real_local_service ... FAILED\n"
        "thread 'api::tests::real_local_service' (1234) panicked at src/api.rs:535:9:\n"
        "left: /private/project\nright: private text\n")
    (tmp_path / "noic-window.txt").write_text(
        "thread 'main' panicked at src/../tests/probe/window.rs:56:7:\n"
        "  File \"/private/noic/native/tests/window.py\", line 18, in main\nValueError: private\n")
    junit(tmp_path, skipped=1, status='<skipped message="private reason" />').rename(tmp_path / "noic-pytest.xml")
    notes = receipt.annotations(tmp_path)
    public = "\n".join(notes)
    assert "api::tests::real_local_service" in public and "src/api.rs:535" in public
    assert "tests/probe/window.rs:56" in public and "window.py:18" in public
    assert RENAME in public and "private" not in public and ".." not in public
    assert all("\n" not in note for note in notes)


def test_timeout_locations_only_record_last_safe_window_transition(tmp_path):
    (tmp_path / "noic-window.txt").write_text(
        "NOIC window step 2 capture=false loading=false posting=false busy=true\n"
        "NOIC window step 6 capture=false loading=false posting=false busy=false\n"
        "NOIC window step 7 capture=false loading=false posting=false busy=false private data\n"
        "NOIC card step 8 capture=true loading=false posting=false busy=false\n"
        "NOIC accessibility step 1\nNOIC accessibility step 2\nNOIC accessibility step 3 private\n"
        "subprocess.TimeoutExpired: Command '/private/other' timed out\n")
    assert set(receipt.annotations(tmp_path)) == {
        "window step 6 capture=false loading=false posting=false busy=false",
        "card step 8 capture=true loading=false posting=false busy=false", "accessibility step 2", "window timeout"}


@pytest.mark.parametrize("missing", ["handoff", "paste", "light", "dark", "capture", "png", "report", "accessibility",
                                     "multiwindow", "storage", "copy", "bundled"])
def test_mac_report_requires_the_private_pasteboard_and_all_native_views(tmp_path, monkeypatch, missing):
    package = make_candidate(tmp_path, monkeypatch)
    if missing == "report":
        report = receipt.verify(package)
        del report["desktop"]["dark"]
        package.with_suffix(".checks.json").write_text(json.dumps(report))
        with pytest.raises(ValueError):
            receipt.verify(package)
        return
    if missing == "multiwindow":
        log = tmp_path / "noic-multiwindow.txt"
        log.write_text(log.read_text(encoding="utf-8").splitlines()[0] + "\n", encoding="utf-8")
    elif missing in ("png", "capture", "storage", "copy"):
        name = missing if missing in ("storage", "copy") else "paste-first"
        shot = tmp_path / f"build/native-light-{name}.png"
        if missing == "png":
            shot.write_bytes(b"incomplete")
        else:
            shot.unlink()
    else:
        window = missing in ("dark", "handoff", "accessibility", "bundled")
        log = tmp_path / ("noic-window.txt" if window else "noic-paste.txt")
        key = {"paste": "Private AppKit pasteboard", "handoff": "same session"}.get(missing, missing)
        log.write_text(log.read_text(encoding="utf-8").replace(key, "unverified"), encoding="utf-8")
    with pytest.raises(ValueError):
        receipt.collect(package)


def test_multiwindow_diagnostics_identify_a_contended_resource_without_echoing_raw_errors(tmp_path):
    (tmp_path / "noic-multiwindow.txt").write_text(
        "ready: 6 windows\nwritten: 6 windows\nreview: 6 windows private\n"
        "unexpected UI error: 暂时无法更新最近会话，请重试\n"
        "unexpected UI error: 本地会话服务未能启动，请重试 private\n"
        "unexpected UI error: /private/project/notes.md\n", encoding="utf-8")
    assert set(receipt.annotations(tmp_path)) == {"multiwindow after written", "multiwindow recent sessions lock"}

@pytest.mark.parametrize(("name", "issue"), [
    ("reply status and value", "status"), ("quote, focused reply, remove", "quote"),
])
def test_require_the_mac_accessibility_adapter_to_complete_each_interaction(tmp_path, name, issue):
    gui_results(tmp_path)
    window = tmp_path / "noic-window.txt"
    missing = window.read_text(encoding="utf-8").replace(f"AppKit accessibility: {name} OK", "")
    window.write_text(missing, encoding="utf-8")
    with pytest.raises(ValueError, match=issue):
        receipt.desktop_results(tmp_path, tmp_path / "build")


def test_mac_report_requires_a_complete_text_input_check_and_redacts_preedit_text(tmp_path):
    gui_results(tmp_path)
    window = tmp_path / "noic-window.txt"
    missing = window.read_text(encoding="utf-8").replace("AppKit text input: preedit, Chinese commit, no send OK", "")
    window.write_text(missing + "NOIC text input marked\nNOIC text input private\n", encoding="utf-8")
    with pytest.raises(ValueError, match="text input"):
        receipt.desktop_results(tmp_path, tmp_path / "build")
    assert receipt.annotations(tmp_path) == ["text input marked"]


def test_a_fresh_reader_must_restore_the_saved_attachment_not_only_open_the_shelf(tmp_path):
    gui_results(tmp_path)
    log = tmp_path / "noic-multiwindow.txt"
    old = log.read_text(encoding="utf-8").replace("copy previewed and restored with exact attachment, ", "", 1)
    log.write_text(old, encoding="utf-8")
    with pytest.raises(ValueError, match="dark concurrent"):
        receipt.desktop_results(tmp_path, tmp_path / "build")
