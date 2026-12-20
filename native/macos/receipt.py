"""Produce a public test record from private runner output. Standard library only."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import xml.etree.ElementTree as ET

PACKAGED_CHECKS = {
    "api::tests::real_local_service",
    "api::tests::upgrades_reuse_the_running_service_until_a_local_command_has_finished",
    "bundled_service_roundtrip",
    "kroki::tests::real_offline_gallery_and_cleanup",
    "workbench::git_tests::native_save_commit_and_publish",
}

CASE_CHECKS = {
    "test_snapshot_repositories.test_repository_marker_uses_the_filesystems_case_rules",
    "test_snapshots.test_undo_keeps_a_file_renamed_only_in_case_where_the_work_tree_ignores_case",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def python_results(xml: Path) -> dict:
    # Pytest parameter IDs, captured stdout, skip reasons and tracebacks can include local paths or user data.
    counts = Counter()
    for suite in ET.parse(xml).iter("testsuite"):
        cases = suite.findall("testcase")
        require(int(suite.get("tests", -1)) == len(cases), "Incomplete Python report")
        for case in cases:
            module = case.get("classname", "").split(".")[-1]
            name = case.get("name", "").partition("[")[0]
            key = f"{module}.{name}"
            require(re.fullmatch(r"[A-Za-z0-9_]+\.test_[A-Za-z0-9_]+", key), "Unexpected Python test identifier")
            require(all(case.find(tag) is None for tag in ("skipped", "failure", "error")), f"Not passed: {key}")
            counts[key] += 1
        require(all(suite.get(tag) == "0" for tag in ("skipped", "failures", "errors")), "Python results incomplete")
    require(CASE_CHECKS.issubset(counts), "Missing case-insensitive filesystem tests")
    return {"passed": sum(counts.values()), "skipped": 0, "checks": dict(sorted(counts.items()))}


def _cargo(log: Path) -> tuple[set[str], set[str]]:
    passed, ignored = set(), set()
    text = log.read_text(encoding="utf-8")
    totals = re.findall(r"^test result: ok\. (\d+) passed; 0 failed; (\d+) ignored;", text, re.M)
    require(len(totals) == 1, "Expected one complete native test binary")
    for line in text.splitlines():
        match = re.fullmatch(r"test ([A-Za-z0-9_:]+)(?: - should panic)? \.\.\. (ok|ignored)(?:, .*)?", line)
        if match:
            name, outcome = match.groups()
            require(name not in passed and name not in ignored, "Duplicate native case")
            (passed if outcome == "ok" else ignored).add(name)
    require((len(passed), len(ignored)) == tuple(map(int, totals[0])), "Incomplete native report")
    return passed, ignored


def native_results(unit: Path, packaged: Path) -> dict:
    passed, deferred = _cargo(unit)
    completed, skipped = _cargo(packaged)
    require(passed and deferred and not skipped and deferred == completed,
            "Packaged run did not cover exactly the deferred native tests")
    return {"passed": len(passed) + len(completed), "skipped": 0,
            "checks": sorted(passed), "packaged": sorted(completed)}


CAPTURES = ("home chat studio editor git confirm reply split canvas renamed code replay annotations compose "
            "paste paste-zoom photo paste-mixed paste-first paste-reopen copy storage").split()


def expected_desktop() -> dict:
    return {"appkitAccessibility": ["composer", "openSearch", "searchField", "closeSearch", "returnToComposer",
                                    "replyStatus", "quote", "replyFocus", "removeQuote"],
            "appkitTextInput": ["preedit", "chineseCommit", "returnDidNotSend"],
            "terminalHandoff": "bidirectional", "terminalClient": "bundled", **{theme: {
        "captures": len(CAPTURES), "pasteboard": "AppKit (isolated)", "exactImages": 3, "sendsWithAttachments": 2,
        "drafts": {"writers": 6, "autosaved": 1, "reviewed": 5, "copies": 6, "reopened": True,
                   "previewed": 6, "restoredAttachment": True, "messages": 0},
        "checks": ["chat", "diagrams", "archiveRestore", "editor", "staging", "commitDialog", "workingCopies",
                   "split", "canvas", "code", "composer", "replay", "file", "table", "remove", "preview", "reopen",
                   "storage"],
    } for theme in ("dark", "light")}}


def desktop_results(temp: Path, build: Path) -> dict:
    # Keep only evidence from complete runs. Logs, screenshots and the private pasteboard stay on the runner.
    window = (temp / "noic-window.txt").read_text(encoding="utf-8", errors="replace").splitlines()
    paste = (temp / "noic-paste.txt").read_text(encoding="utf-8", errors="replace").splitlines()
    concurrent = (temp / "noic-multiwindow.txt").read_text(encoding="utf-8", errors="replace").splitlines()
    require("bundled terminal → native → terminal: same session, both directions OK" in window,
            "Missing bundled terminal handoff")
    require("AppKit accessibility: composer, open search, search field, close search, return OK" in window,
            "Missing AppKit accessibility round trip")
    require("AppKit accessibility: reply status and value OK" in window, "Missing AppKit reply status")
    require("AppKit accessibility: quote, focused reply, remove OK" in window, "Missing AppKit quote interaction")
    require("AppKit text input: preedit, Chinese commit, no send OK" in window, "Missing AppKit text input check")
    require("Private AppKit pasteboard" in paste, "Missing isolated macOS pasteboard")
    for theme in ("dark", "light"):
        require(f"{theme}: working copies, split, canvas, code, composer and replay OK" in window,
                f"Incomplete {theme} workbench test")
        require(f"{theme}: chat, diagrams, archive/restore, editor, staging and commit dialog OK" in window,
                f"Incomplete {theme} window test")
        require(f"{theme}: 2 sends, 3 exact image parts, file, table, remove, preview and reopen OK" in paste,
                f"Incomplete {theme} pasteboard test")
        require(f"{theme}: 6 writers, 1 autosave, 5 conflicts reviewed, 6 complete copies, 1 fresh reader, "
                "copy previewed and restored with exact attachment, storage verified, 0 messages" in concurrent,
                f"Incomplete {theme} concurrent draft test")
        for view in CAPTURES:
            path = build / f"native-{theme}-{view}.png"
            require(path.is_file() and not path.is_symlink(), f"Missing {theme} {view} capture")
            with path.open("rb") as f:
                header = f.read(24)
            require(header[:16] == b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" and len(header) == 24
                    and min(int.from_bytes(header[i:i + 4], "big") for i in (16, 20)) > 200,
                    f"Invalid {theme} {view} capture")
    return expected_desktop()


def safari_results(record: dict) -> dict:
    require(isinstance(record, dict) and set(record) == {"browser", "version", "checks"} and
            record["browser"] == "Safari" and isinstance(record["version"], str) and
            re.fullmatch(r"[0-9]{1,3}(\.[0-9]{1,4}){0,3}", record["version"]) and
            record["checks"] == ["landing", "input", "clear"], "Incomplete Safari results")
    return record


def digest(package: Path) -> str:
    h = hashlib.sha256()
    with package.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def collect(package: Path) -> None:
    temp = Path(os.environ["RUNNER_TEMP"])
    py = python_results(temp / "noic-pytest.xml")
    rust = native_results(temp / "noic-cargo.txt", temp / "noic-bundle.txt")
    require(PACKAGED_CHECKS.issubset(rust["packaged"]), "Missing native integration tests")
    system = platform.mac_ver()[0]
    require(platform.machine() == "arm64" and bool(system), "Apple Silicon runner required")
    report = {
        "schema": 1, "commit": os.environ["GITHUB_SHA"], "run": os.environ["GITHUB_RUN_ID"],
        "architecture": "arm64", "macOS": system, "archive": package.name, "sha256": digest(package),
        "python": py, "rust": rust, "desktop": desktop_results(temp, package.parent / "build"),
        "safari": safari_results(json.loads((temp / "noic-safari.json").read_text(encoding="utf-8"))),
    }
    package.with_suffix(".checks.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    message = (f"Python {py['passed']} passed, Rust {rust['passed']} passed "
               f"({len(rust['packaged'])} with bundled resources), 0 skipped. macOS {system} arm64. "
               f"Verified Safari {report['safari']['version']}, AppKit controls and quote focus, terminal, "
               f"Chinese text input, pasteboard, six concurrent writers and "
               f"{2 * len(CAPTURES)} window captures.")
    print(f"::notice title=NOIC tests::{message}")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as out:
            print(f"### {package.name}\n\n{message}\n\nFilesystem and bundled checks\n", file=out)
            for name in sorted(CASE_CHECKS) + rust["packaged"]:
                print(f"- Passed `{name}`", file=out)


def installed_checks(package: Path, window: dict) -> list[dict[str, int]]:
    version = package.name.removeprefix("NOIC-").removesuffix("-macos-arm64.zip")
    require(isinstance(window, dict) and set(window) == {"appKit", "webKit", "version", "profile", "samples"} and
            window["appKit"] is True and window["webKit"] is True and window["version"] == version and
            window["profile"] == "empty", "Missing application window or WebKit evidence for this version")
    samples = window["samples"]
    keys = {"windowMs", "serviceMs", "appRssKiB", "serviceRssKiB"}
    require(isinstance(samples, list) and len(samples) == 3, "Expected three isolated launches")
    for sample in samples:
        require(isinstance(sample, dict) and set(sample) == keys and
                all(type(n) is int and n > 0 for n in sample.values()), "Invalid launch measurement")
    return samples


def verify(package: Path) -> dict:
    data = json.loads(package.with_suffix(".checks.json").read_text(encoding="utf-8"))
    require(data.get("schema") == 1 and data.get("architecture") == "arm64", "Invalid release report")
    require(data.get("commit") == os.environ["GITHUB_SHA"] and data.get("run") == os.environ["GITHUB_RUN_ID"],
            "Different source or workflow run")
    require(data.get("archive") == package.name and data.get("sha256") == digest(package), "Archive mismatch")
    require(data.get("desktop") == expected_desktop(), "Incomplete desktop results")
    safari_results(data.get("safari"))
    py, rust = data["python"], data["rust"]
    require(py["skipped"] == rust["skipped"] == 0, "Skipped release checks")
    require(all(type(v) is int and v > 0 for v in py["checks"].values()), "Invalid Python check count")
    require(py["passed"] == sum(py["checks"].values()) and CASE_CHECKS.issubset(py["checks"]),
            "Invalid Python check totals")
    cases = rust["checks"] + rust["packaged"]
    require(rust["passed"] == len(cases) == len(set(cases)) and
            PACKAGED_CHECKS.issubset(rust["packaged"]), "Invalid native check totals")
    if any(field in data for field in ("signature", "window", "candidate")):
        installed_checks(package, data.get("window"))
        distribution_proof(data.get("signature"), data.get("candidate"), data["sha256"])
    return data


def distribution_proof(proof: dict, original: str, final: str) -> dict:
    require(isinstance(proof, dict) and isinstance(original, str) and re.fullmatch(r"[a-f0-9]{64}", original),
            "Missing signature or candidate digest")
    signed, count = proof.get("notarized"), proof.get("arm64")
    require(type(signed) is bool and type(count) is int and count > 0, "Invalid signing result")
    expected = {"identity": "Developer ID Application" if signed else "ad-hoc", "notarized": signed,
                "gatekeeper": "accepted" if signed else "not assessed", "hardened": "all" if signed else "shell",
                "arm64": count, "minimumOS": "13.0"}
    require(proof == expected, "Incomplete signing verification")
    # Only a successful signing and stapling step may change the tested archive.
    require((final != original) == signed, "Unexpected change to candidate archive")
    return expected


def finalize(candidate: Path, release: Path, proof: dict, window: dict) -> None:
    data = verify(candidate)
    samples = installed_checks(release, window)
    require(candidate.name == release.name, "Release file name changed")
    final_hash = digest(release)
    expected = distribution_proof(proof, data["sha256"], final_hash)
    signed, count = expected["notarized"], expected["arm64"]
    data.update(signature=expected, window=window, candidate=data["sha256"], sha256=final_hash)
    release.with_suffix(".checks.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    release.with_suffix(".zip.sha256").write_text(f"{final_hash}  {release.name}\n", encoding="utf-8")
    print(f"::notice title=NOIC distribution::{expected['identity']}, notarized={signed}, Mach-O={count}")
    windows = sorted(s["windowMs"] for s in samples)
    services = sorted(s["serviceMs"] for s in samples)
    rss = sorted(s["appRssKiB"] + s["serviceRssKiB"] for s in samples)
    print(f"::notice title=NOIC launch::Three empty profiles, medians: window {windows[1]} ms, "
          f"service {services[1]} ms, app + service RSS {rss[1]} KiB after 2 s")


def annotations(folder: Path) -> list[str]:
    # Annotations are public. Never forward free-form UI messages, file names or process arguments.
    notes = set()
    xml = folder / "noic-pytest.xml"
    if xml.exists():
        try:
            python_results(xml)
        except ValueError as exc:
            if re.fullmatch(r"Not passed: [A-Za-z0-9_.]+", str(exc)):
                notes.add(str(exc))
            else:
                notes.add("Incomplete Python test report")
        except ET.ParseError:
            notes.add("Malformed Python test report")
    for suffix in ("cargo", "bundle", "window", "paste", "multiwindow"):
        path = folder / f"noic-{suffix}.txt"
        if not path.exists():
            continue
        log = path.read_text(encoding="utf-8", errors="replace")
        if suffix in ("window", "paste", "multiwindow"):
            if "subprocess.TimeoutExpired:" in log:
                notes.add(f"{suffix} timeout")
            for text, code in (
                ("暂时无法更新最近会话，请重试", "recent sessions lock"),
                ("本地会话服务未能启动，请重试", "service startup"),
                ("本地服务连接中断", "service disconnected"),
                ("无法识别本地服务", "service address"),
                ("暂时无法写入项目索引，请重试", "project index lock"),
                ("草稿正在写入，请稍后再试", "draft lock"),
            ):
                if f"unexpected UI error: {text}" in log.splitlines():
                    notes.add(f"{suffix} {code}")
            if suffix == "multiwindow":
                stages = re.findall(r"^(ready|written|review|copied): 6 windows$", log, re.M)
                if stages:
                    notes.add(f"multiwindow after {stages[-1]}")
            controls = re.findall(r"^NOIC (accessibility step [1-4])$", log, re.M)
            if controls:
                notes.add(controls[-1])
            composition = re.findall(r"^NOIC (text input (?:started|marked|replaced|committed))$", log, re.M)
            if composition:
                notes.add(composition[-1])
            for panel in ("window", "card"):
                stages = re.findall(rf"^NOIC ({panel} step [0-9]{{1,2}} capture=(?:true|false) loading=(?:true|false)"
                                    r" posting=(?:true|false) busy=(?:true|false))$", log, re.M)
                if stages:
                    notes.add(stages[-1])
        notes.update(re.findall(r"^test ([A-Za-z0-9_:]+) \.\.\. FAILED$", log, re.M))
        for name, number in re.findall(r"panicked at (?:src/\.\./)?((?:src|tests)/[\w/]+\.rs):(\d+):", log):
            notes.add(f"{name}:{number}")
        for name, number in re.findall(r'File "[^"\n]*?/(?:native/)?tests/(\w+\.py)", line (\d+)', log):
            notes.add(f"{name}:{number}")
    return sorted(notes)[:15]


def main() -> None:
    actions = {"collect": collect, "verify": verify, "finalize": finalize}
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("action", choices=[*actions, "failures"])
    cli.add_argument("archive", type=Path)
    cli.add_argument("--candidate", type=Path)
    args = cli.parse_args()
    if args.action == "failures":
        for note in annotations(args.archive):
            print(f"::error title=NOIC check::{note}")
    elif args.action == "finalize":
        if not args.candidate:
            cli.error("finalize requires --candidate")
        temp = Path(os.environ["RUNNER_TEMP"])
        signature = json.loads((temp / "noic-signature.json").read_text(encoding="utf-8"))
        window = json.loads((temp / "noic-window.json").read_text(encoding="utf-8"))
        finalize(args.candidate, args.archive, signature, window)
    else:
        actions[args.action](args.archive)


if __name__ == "__main__":
    main()
