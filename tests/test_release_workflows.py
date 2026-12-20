"""Publishing must validate the release ref, not rely on an unrelated green main build."""
from pathlib import Path
import hashlib
import json
import os
import re
import subprocess
import textwrap

import pytest

from freehand import __version__

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"


def test_desktop_package_and_lockfile_versions_match_the_cli():
    package = json.loads((ROOT / "desktop" / "package.json").read_text())
    lock = json.loads((ROOT / "desktop" / "package-lock.json").read_text())
    assert package["version"] == __version__
    assert lock["version"] == __version__
    assert lock["packages"][""]["version"] == __version__


def job(source, name):
    match = re.search(rf"(?ms)^  {re.escape(name)}:\n(.*?)(?=^  [\w-]+:\n|\Z)", source)
    assert match, f"Missing workflow job: {name}"
    return match.group(1)


@pytest.mark.parametrize("workflow,publisher", [("release.yml", "pypi"), ("desktop-release.yml", "package")])
def test_publishers_require_the_shared_checks_on_the_release_ref(workflow, publisher):
    source = (WORKFLOWS / workflow).read_text()
    checks = job(source, "checks")
    assert checks.strip() == "uses: ./.github/workflows/ci.yml"
    publishing = job(source, publisher)
    assert "    needs: checks\n" in publishing
    assert not re.search(r"^    (if|continue-on-error):", publishing, re.MULTILINE)
    assert "ref:" not in source


def test_shared_checks_cover_supported_platforms_browser_runtime_install_and_dependencies():
    source = (WORKFLOWS / "ci.yml").read_text()
    assert "  workflow_call:\n" in source
    tests = job(source, "core")
    assert "os: [ubuntu-latest, macos-latest]" in tests
    assert 'python: ["3.10", "3.14"]' in tests
    assert "pytest -q --suite=core" in tests
    quality = job(source, "quality")
    for command in ("pyflakes src tests .github/scripts", "node --check", "uv build", "actionlint"):
        assert command in quality
    browser = job(source, "browser")
    assert "--suite=browser --require-browser" in browser
    assert "os: [ubuntu-latest, macos-latest]" in browser
    assert "shard: [1, 2, 3]" in browser
    assert "--shard=${{ matrix.shard }}/3" in browser
    assert "--python 3.9" in job(source, "runtime-python39")
    assert 'sh install.sh' in job(source, "install-script")
    dependencies = job(source, "desktop-dependencies")
    commands = ("npm ci", "python3 ../.github/scripts/npm_audit.py", "npm run test:build-deps", "npm run test:updates")
    positions = [dependencies.index(command) for command in commands]
    assert positions == sorted(positions)
    assert "--omit" not in dependencies
    assert "continue-on-error" not in source


def test_lockfile_excludes_the_reported_vulnerable_build_dependencies():
    lock = json.loads((ROOT / "desktop" / "package-lock.json").read_text())
    seen = set()
    for path, package in lock["packages"].items():
        name = path.rsplit("/", 1)[-1]
        if name not in ("minimatch", "cross-spawn"):
            continue
        seen.add(name)
        version = tuple(int(part) for part in package["version"].split("."))
        if name == "cross-spawn":
            assert version >= (7, 1, 0), (path, version)
        else:
            assert version < (7, 0, 0) or version >= (11, 0, 1), (path, version)
    assert seen == {"minimatch", "cross-spawn"}


def test_desktop_build_node_requirement_matches_the_toolchain_and_docs():
    package = json.loads((ROOT / "desktop" / "package.json").read_text())
    assert package["engines"]["node"] == ">=22.12.0"
    for workflow in ("ci.yml", "desktop-release.yml"):
        source = (WORKFLOWS / workflow).read_text()
        assert re.search(r"node-version: [\"']22[\"']", source)
        assert not re.search(r"node-version: [\"']20[\"']", source)
    for name in ("README.md", "README.zh-CN.md", "desktop/README.md"):
        source = (ROOT / name).read_text()
        assert "Node 22.12" in source
        assert "Linux" in source and "Apple Silicon" in source and "Electron" in source
        assert "coming soon" not in source


def test_fork_quickstart_and_package_metadata_use_this_checkout():
    project = (ROOT / "pyproject.toml").read_text()
    assert 'Homepage = "https://github.com/TheBlueZones/NOIC"' in project
    release = json.loads((ROOT / "desktop" / "package.json").read_text())["version"]
    for readme in ROOT.glob("README*.md"):
        source = readme.read_text()
        assert f"git clone --branch noic-v{release} " in source, readme
        assert "python scripts/try_noic.py" in source and "noic --live" in source
        assert "docs/security.md" in source and "native/NOTICE.md" in source
        assert "TheBlueZones/NOIC" in source and "microsoft/FreeHand" in source
        assert "freehand-ai" not in source and "noic login" in source
        assert "curl " not in source and "git clone" in source
        for target in re.findall(r'\]\(([^)]+)\)|(?:srcset|src|href)="([^"]+)"', source):
            path = (target[0] or target[1]).split("#")[0].split("?")[0]
            if path and not path.startswith("https://"):
                assert (ROOT / path).is_file(), path


def test_workflows_declare_least_privilege_permissions_and_pin_third_party_actions():
    sha_ref = re.compile(r"uses:\s+[\w.-]+/[\w.-]+@[0-9a-f]{40}\b")
    for path in sorted(WORKFLOWS.glob("*.yml")):
        source = path.read_text()
        assert re.search(r"(?m)^permissions:\n  contents: read\n", source), path.name
        for line in source.splitlines():
            stripped = line.strip()
            if stripped.startswith("- uses:") or stripped.startswith("uses:"):
                if "./.github/" in stripped:
                    continue
                assert sha_ref.search(stripped), (path.name, stripped)
    desktop_release = (WORKFLOWS / "desktop-release.yml").read_text()
    assert "APPLE_API_KEY_PATH" not in desktop_release
    assert re.search(r"(?ms)allow_unsigned:.*?default:\s*false\b", desktop_release)
    assert "if: runner.os == 'macOS' && !inputs.allow_unsigned" in desktop_release


def test_signing_secrets_reach_only_the_macos_build_and_publish_drops_checkout_credentials():
    source = (WORKFLOWS / "desktop-release.yml").read_text()
    package = job(source, "package")
    job_env = re.search(r"(?ms)^    env:\n(.*?)^    steps:", package).group(1)
    assert "secrets." not in job_env                            # not to uv sync, npm ci or the tests
    build = re.search(r"(?ms)^      - name: Build self-contained CLI and installers\n(.*?)(?=^      - )", package)
    assert build
    for name in ("MAC_CSC_LINK", "MAC_CSC_KEY_PASSWORD", "APPLE_API_KEY_ID", "APPLE_API_ISSUER"):
        assert f"runner.os == 'macOS' && secrets.{name}" in build.group(1)
    assert package.index("npm ci") < package.index("secrets.MAC_CSC_LINK")
    publish = job(source, "publish")
    checkout = publish.split("- uses: actions/checkout", 1)[1].split("- ", 1)[0]
    assert "persist-credentials: false" in checkout
    assert "npm ci --ignore-scripts" in publish


def test_desktop_main_ipc_handlers_validate_trusted_sender():
    main = (ROOT / "desktop" / "main.js").read_text()
    blocks = re.findall(r"(?ms)^ipcMain\.(?:handle|on)\(\"([^\"]+)\",(.*?)(?=^\}\);|(?<=\);\n)|\Z)", main)
    assert blocks
    for channel, body in blocks:
        if channel.startswith("notice-"):
            assert "event.sender" in body, channel
        else:
            assert "trusted(event)" in body or "assertTrusted(event)" in body, channel


def test_one_required_result_checks_skips_and_failures_without_skipping_the_workflow():
    source = (WORKFLOWS / "ci.yml").read_text()
    assert "paths-ignore:" not in source and "paths:" not in source.split("jobs:")[0]
    assert "cancel-in-progress:" in source and "github.event_name == 'pull_request'" in source
    assert "group: ci-${{ github.workflow }}-" in source
    result = job(source, "result")
    assert "name: CI result" in result and "if: always()" in result
    checks = re.findall(r"^  ([\w-]+):$", source.split("jobs:", 1)[1], re.MULTILINE)
    needs = re.search(r"needs: \[([^]]+)\]", result).group(1).split(", ")
    assert set(needs) == set(checks) - {"result"}
    assert "toJSON(needs)" in result and "ci.py result" in result
    for name in set(needs) - {"scope", "quality"}:
        source_job = job(source, name)
        assert "needs: [scope, quality]" in source_job
        assert "if: needs.scope.outputs.full == 'true'" in source_job
    for name in ("core", "browser"):
        source_job = job(source, name)
        assert "--durations=20" in source_job and "--junitxml=" in source_job
        assert "if: always()" in source_job and "actions/upload-artifact@" in source_job


def test_packaging_uses_validated_sources_and_smoke_tests_the_native_bundle_instead_of_repeating_pytest():
    source = (WORKFLOWS / "desktop-release.yml").read_text()
    package = job(source, "package")
    assert "needs: checks" in package
    assert "pytest" not in package and "pyflakes" not in package
    for command in ("npm_audit.py", "npm run test:build-deps", "npm run bundle:cli", "npx electron-builder"):
        assert command in package
    bundle = (ROOT / "desktop" / "scripts" / "bundle-cli.sh").read_text()
    assert 'NOIC_HOME="$profile" desktop/runtime/noic/noic --version' in bundle


def test_desktop_publishing_joins_all_platforms_and_never_lets_builders_upload():
    source = (WORKFLOWS / "desktop-release.yml").read_text()
    package = job(source, "package")
    assert "--publish never" in package and "--publish always" not in source
    assert "contents: write" not in package and "GH_TOKEN" not in package
    assert "npm run test:updates" in package
    assert "forceCodeSigning=true" in package and "stapler validate" in package
    assert "freehandUpdateChannel" in package and "freehandMacSigned" in package
    assert "options: [preview, stable]" in source and "default: preview" in source
    assert "group: desktop-release" in source and "cancel-in-progress: false" in source
    publishing = job(source, "publish")
    assert "needs: [checks, package]" in publishing
    assert "if: inputs.publish" in publishing
    assert "always()" not in publishing and "continue-on-error" not in source
    assert "merge-multiple: true" not in publishing
    assert publishing.index("release-updates.js merge") < publishing.index("release-updates.js publish")
    assert "RELEASE_COMMIT: ${{ github.sha }}" in publishing


def test_noic_desktop_never_checks_the_upstream_release_feed():
    source = (ROOT / "desktop/main.js").read_text()
    assert 'require("./updates")' not in source
    assert 'require("electron-updater")' not in source
    assert "setTimeout(() => checkUpdates()" not in source
    assert "microsoft/FreeHand" not in source
    package = json.loads((ROOT / "desktop/package.json").read_text())
    assert package["build"]["publish"] is None


def test_linux_desktop_release_builds_and_collects_rpm_alongside_existing_formats():
    package = json.loads((ROOT / "desktop" / "package.json").read_text())
    assert package["build"]["linux"]["target"] == ["AppImage", "deb", "rpm"]
    assert package["homepage"] == "https://github.com/TheBlueZones/NOIC"
    assert package["build"]["linux"]["maintainer"] == "NOIC contributors"
    source = (WORKFLOWS / "desktop-release.yml").read_text()
    packaging = job(source, "package")
    # The native Ubuntu runner is x64; the bundled CLI and Electron must have the same architecture.
    assert "os: [macos-15, macos-15-intel, ubuntu-24.04]" in packaging
    linux_deps = re.search(
        r"(?ms)^      - name: Install Linux packaging tools\n(.*?)(?=^      - )", packaging,
    )
    assert linux_deps
    assert "if: runner.os == 'Linux'" in linux_deps.group(1)
    assert "sudo apt-get install -y --no-install-recommends rpm xz-utils" in linux_deps.group(1)
    assert packaging.index("Install Linux packaging tools") < packaging.index("npm run bundle:cli")
    for suffix in ("AppImage", "deb", "rpm"):
        assert f"            desktop/dist/*.{suffix}\n" in packaging
    # Builders retain every configured format; only the joined job can publish.
    assert "--publish always" not in source
    assert "release-updates.js publish" in job(source, "publish")
    assert "npx electron-builder --publish never $extra" in packaging


def test_native_apple_silicon_preview_tests_before_packaging_and_only_drafts_on_its_own_tags():
    workflow = (WORKFLOWS / "noic-macos.yml").read_text()
    assert "tags: ['noic-v*']" in workflow
    build = job(workflow, "package")
    assert "contains(github.ref_name, '+build.') && 'macos-26' || 'macos-15'" in build
    assert 'test "$(uname -m)" = arm64' in build and "persist-credentials: false" in build
    assert "uv sync --locked --extra dev --reinstall-package noic-ai" in build
    assert "test_a_reply_branches_into_a_new_chat_that_holds_the_conversation_up_to_it" in build
    assert "test_queue_state_ids_attachment_recovery_and_exact_withdrawal" in build
    for check in ("tests/test_noic_demo.py", "tests/test_check_snapshots.py",
                  "test_session_mcp_stdio_is_real_private_and_literal",
                  "test_two_prompts_run_concurrently_with_distinct_cwds_and_mcp",
                  "test_the_model_reaches_a_server_with_a_command",
                  "test_mcp_lists_the_servers_and_the_tools_of_the_one_picked",
                  "test_repainting_history_preserves_scroll_selection_search_and_partial_stream",
                  "test_identical_markdown_followups_keep_distinct_reply_boundaries_for_other_windows",
                  "test_reply_boundaries_follow_unsent_active_text_and_queued_photos_on_stop",
                  "test_invalid_reply_lengths_do_not_enter_the_queue",
                  "test_reply_boundaries_are_local_to_the_pending_queue_and_never_reach_the_provider",
                  "test_a_closed_browser_stops_the_original_reply_without_a_second_error_response",
                  "test_reply_still_reports_non_connection_errors",
                  "test_browser_leaving_an_idle_connection_while_waiting_for_the_next_request",
                  "test_tasks_count_only_other_running_sessions_in_the_same_resolved_folder",
                  "test_streamed_output_is_bounded_and_cannot_bleed_into_a_later_command",
                  "test_list_worktrees_keeps_real_paths_and_rejects_incomplete_records"):
        assert build.index(check) < build.index("python native/bundle.py")
    assert "cargo test --locked --all-features" in build
    assert 'test "${GITHUB_REF_NAME%%+*}" = "noic-v$version"' in build
    assert "contents: write" not in build and "secrets." not in build
    assert build.index("cargo test --locked") < build.index("python native/bundle.py") < build.index("ditto -c")
    for path in ("MacOS/noic-desktop", "Resources/core/noic"):
        assert f'lipo "$app/Contents/{path}" -verify_arch arm64' in build
    assert "codesign --verify --deep --strict" in build
    draft = job(workflow, "draft")
    assert "needs: distribution" in draft and "if: github.ref_type == 'tag'" in draft
    assert draft.index("sha256sum -c") < draft.index("gh release create")
    assert "--verify-tag --draft --prerelease" in draft and "--clobber" not in draft
    cargo = (ROOT / "native/Cargo.toml").read_text()
    assert re.search(rf'(?m)^version = "{re.escape(__version__)}"$', cargo)


def test_mac_archive_is_extracted_verified_and_run_from_an_empty_profile_before_upload():
    workflow = (WORKFLOWS / "noic-macos.yml").read_text()
    build = job(workflow, "package")
    steps = [
        "test_trash_confirmation_also_checks_the_history_and_stops_for_live_shells",
        "test_rewind_rechecks_the_shown_history_and_respects_a_terminal_writer",
        "test_ignored_file_created_after_a_tracked_deletion_is_not_overwritten",
        "python native/bundle.py",
        'ditto -c -k --keepParent build/NOIC.app "$PACKAGE"',
        'ditto -x -k "$PACKAGE" "$folder"',
        'app="$folder/NOIC.app"',
        'codesign --verify --deep --strict "$app"',
        'env -i PATH=/usr/bin:/bin HOME="$profile" NOIC_HOME="$profile"',
        '"$app/Contents/MacOS/noic-desktop" --check-install',
        "actions/upload-artifact",
    ]
    cursor = 0
    for token in steps:
        cursor = build.index(token, cursor) + len(token)
    assert 'profile=$(mktemp -d' in build and 'folder="$stage/安装 检查"' in build


@pytest.mark.parametrize("suffix", ["", "+build.2"])
@pytest.mark.parametrize("signed", [False, True])
def test_preview_draft_pins_check_results_installation_notes_and_assets_to_the_same_build(tmp_path, suffix, signed):
    workflow = (WORKFLOWS / "noic-macos.yml").read_text()
    script = textwrap.dedent(job(workflow, "draft").split("run: |\n", 1)[1])
    # Exercise the Linux shell step offline. The macOS test runner ships shasum instead of sha256sum.
    stub = """
    gh() { printf '%s\\n' "$@" > arguments; }
    if ! command -v sha256sum >/dev/null; then sha256sum() { shasum -a 256 "$@"; }; fi
    """
    tag = f"noic-v{__version__}{suffix}"
    env = dict(PATH=os.defpath, GITHUB_REF_NAME=tag, GITHUB_SERVER_URL="https://github.com",
               GITHUB_REPOSITORY="sample/noic", GITHUB_RUN_ID="1234", GITHUB_SHA="a" * 40, RUNNER_TEMP=str(tmp_path))

    def run(*, update=True):
        if update:
            env["REPORT_SHA256"] = hashlib.sha256((tmp_path / report).read_bytes()).hexdigest()
        return subprocess.run(["bash", "-eu", "-c", stub + script], env=env, cwd=tmp_path).returncode

    archive = f"NOIC-{__version__}-macos-arm64.zip"
    checksum = archive + ".sha256"
    payload = b"preview"
    digest = hashlib.sha256(payload).hexdigest()
    (tmp_path / archive).write_bytes(payload)
    (tmp_path / checksum).write_text(f"{digest}  {archive}\n")
    report = archive.removesuffix(".zip") + ".checks.json"
    checks = {"schema": 1, "archive": archive, "sha256": digest, "run": "1234", "commit": "a" * 40,
              "architecture": "arm64", "python": {"passed": 42, "skipped": 0}, "rust": {"passed": 336, "skipped": 0}}
    signature = {"identity": "Developer ID Application" if signed else "ad-hoc", "notarized": signed,
                 "gatekeeper": "accepted" if signed else "not assessed", "hardened": "all" if signed else "shell"}
    checks["signature"] = signature
    (tmp_path / report).write_text(json.dumps(checks))
    # An extra archive must not become a release asset through a wildcard.
    (tmp_path / "NOIC-old.zip").write_bytes(payload)
    assert run() == 0
    args = (tmp_path / "arguments").read_text().splitlines()
    assert args[:6] == ["release", "create", tag, archive, checksum, report]
    assert "NOIC-old.zip" not in args
    notes = Path(args[args.index("--notes-file") + 1]).read_text(encoding="utf-8")
    assert ("未经 Apple 公证" in notes) is not signed
    assert ("已通过 Apple 公证" in notes) is signed
    for token in (digest, report, "42", "336", f"shasum -a 256 -c {checksum}", "免登录体验",
                  f"sample/noic/blob/{tag}/native/README.md", "sample/noic/actions/runs/1234"):
        assert token in notes
    (tmp_path / "arguments").unlink()
    (tmp_path / report).write_text(json.dumps({**checks, "extra": "unexpected"}))
    assert run(update=False) != 0 and not (tmp_path / "arguments").exists()
    for patch in [{"commit": "c" * 40}, {"run": "2000"}, {"archive": "other.zip"}, {"sha256": "b" * 64},
                  {"signature": {**signature, "notarized": not signed}},
                  {"signature": {**signature, "gatekeeper": "rejected"}},
                  {"python": {"passed": 41, "skipped": 1}}, {"rust": {"passed": 0, "skipped": 0}}]:
        (tmp_path / report).write_text(json.dumps({**checks, **patch}))
        assert run() != 0 and not (tmp_path / "arguments").exists()
    (tmp_path / report).write_text(json.dumps(checks))
    for invalid in [f"{digest}  NOIC-old.zip\n", f"{'0' * 64}  {archive}\n"]:
        (tmp_path / checksum).write_text(invalid)
        assert run() != 0 and not (tmp_path / "arguments").exists()


def test_native_mac_pipeline_accounts_for_deferred_cases_and_runs_real_windows_with_private_fixtures():
    flow = (WORKFLOWS / "noic-macos.yml").read_text()
    package = job(flow, "package")
    assert "branches: [noic-freehand-style]" in flow
    for probe in ("window.py", "paste.py", "multiwindow.py", "probe/tour.rs", "probe/window.rs",
                  "probe/mac_paste.rs", "probe/mac_accessibility.rs", "probe/mac_input.rs", "probe/draft_race.rs"):
        assert f"'native/tests/{probe}'" in flow.split("workflow_dispatch:")[0]
    assert "tests/test_mac_signing.py" in package and "tests/test_mac_receipt.py" in package
    assert '--junitxml="$RUNNER_TEMP/noic-pytest.xml"' in package
    assert "noic-cargo.txt" in package and "noic-bundle.txt" in package
    assert "NOIC_WINDOW_RELEASE: '1'" in package and "NOIC_WINDOW_COMPACT: '1'" in package
    assert "tests/test_chatgpt_check.py" in package
    assert "tests/test_storage_report.py" in package and "tests/test_local_storage.py" in package
    assert "tests/test_daemon.py" in package
    assert "tests/test_hardening.py::test_gc_preserves_unmounted_snapshots_and_trashed_traces" in package
    assert "id: bundled" in package and "steps.bundled.outcome == 'success'" in package
    assert "secrets." not in package and "contents: write" not in package
    cursor = 0
    for part in ("python native/bundle.py", "build/native-resources", "-- --ignored", "python native/tests/window.py",
                 "python native/tests/paste.py", "python native/tests/multiwindow.py --rounds 2",
                 "noic-multiwindow.txt", '--check-install', 'receipt.py collect "$PACKAGE"',
                 'receipt.py verify "$PACKAGE"', "upload-artifact", "macos-arm64.checks.json"):
        cursor = package.index(part, cursor) + len(part)
    signer = (ROOT / "native/bundle.py").read_text()
    assert '"native/macos/signing.py", "preview"' in signer
    assert '"--deep", "--sign"' not in signer
    assert '"LSMinimumSystemVersion": "13.0"' in signer


def test_only_a_tag_can_sign_in_the_clean_second_job():
    flow = (WORKFLOWS / "noic-macos.yml").read_text()
    distribution = job(flow, "distribution")
    assert "needs: package" in distribution and "contents: write" not in distribution
    assert "persist-credentials: false" in distribution and "sparse-checkout: native/macos" in distribution
    before, protected = distribution.split("      - name: Sign and notarize", 1)
    signing, after = protected.split("      - name:", 1)
    assert "secrets." not in before + after
    assert "receipt.py verify" in before and "codesign --verify --deep --strict" in before
    assert "if: github.ref_type == 'tag'" in signing and "signing.py distribute" in signing
    keys = ("MAC_CSC_LINK", "MAC_CSC_KEY_PASSWORD", "APPLE_API_KEY_ID", "APPLE_API_ISSUER", "APPLE_API_KEY_CONTENT")
    for key in keys:
        assert f"secrets.{key}" in signing
    assert "vars.NOIC_REQUIRE_NOTARIZATION" in signing
    assert "--check-install" not in signing and "noic-desktop" not in signing
    assert "signing.py verify" in after and "--notarized" in after
    assert after.index("ditto -x") < after.index("--check-install") < after.index("receipt.py finalize")
    landing = after.index("native/macos/landing.js")
    assert after.index("verify_window.swift") < landing < after.index("receipt.py finalize")
    assert after.index("receipt.py finalize") < after.index("actions/upload-artifact")
    assert 'report_sha256: ${{ steps.verified.outputs.report_sha256 }}' in distribution
    assert after.index('verify "release/$PACKAGE"') < after.index("report_sha256=") < after.index("upload-artifact")
    assert "REPORT_SHA256: ${{ needs.distribution.outputs.report_sha256 }}" in job(flow, "draft")


def test_mac_window_check_typechecks_on_the_main_actor_before_the_long_build():
    flow = (WORKFLOWS / "noic-macos.yml").read_text()
    package = job(flow, "package")
    check = "xcrun swiftc -swift-version 5 -parse-as-library"
    assert package.index(check + " -typecheck native/macos/verify_window.swift") < package.index("uv sync --locked")
    assert check + " native/macos/verify_window.swift" in job(flow, "distribution")
    swift = (ROOT / "native/macos/verify_window.swift").read_text()
    assert "@main" in swift and "@MainActor\n    static func main()" in swift
    assert swift.index("static func main()") < swift.index("try checkInstalledApp(")


def test_bundler_is_locked_without_shipping_the_build_backend():
    # An unpinned packager can silently change runtime hooks and therefore the contents of the signed app.
    bundle = (ROOT / "desktop/scripts/bundle-cli.sh").read_text()
    assert "uv run --locked --group bundle pyinstaller" in bundle
    assert "--exclude-module setuptools" in bundle
    lock = (ROOT / "uv.lock").read_text()
    for name in ("pyinstaller", "pyinstaller-hooks-contrib"):
        assert f'\nname = "{name}"\n' in lock
    # The lightweight version check alone cannot tell whether CLI dependencies made it into the bundle.
    assert 'NOIC_HOME="$profile" desktop/runtime/noic/noic --help' in bundle


def test_safari_uses_the_unpacked_core_only_on_ephemeral_hosted_macs_before_signing():
    flow = (WORKFLOWS / "noic-macos.yml").read_text()
    package = job(flow, "package")
    assert "tests/test_mac_safari.py" in package
    enable = "sudo -n /usr/bin/safaridriver --enable"
    check = 'native/macos/safari.py" "$app/Contents/Resources/core/noic"'
    assert package.index('test "$RUNNER_ENVIRONMENT" = github-hosted') < package.index(enable)
    assert package.index("--check-install") < package.index(enable) < package.index(check)
    assert package.index(check) < package.index("receipt.py collect")
    assert "safaridriver" not in job(flow, "distribution")
