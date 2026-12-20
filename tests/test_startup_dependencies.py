"""Measure dependencies instead of wall time so startup checks also work on busy CI machines."""
import json
import subprocess
import sys
import textwrap
from pathlib import Path

import pytest


def loaded(tmp_path, code):
    # pytest itself imports terminal libraries, so every observation starts in a fresh interpreter.
    script = "import json, sys\n" + textwrap.dedent(code) + "\nprint(json.dumps(sorted(sys.modules)))"
    run = subprocess.run([sys.executable, "-c", script], cwd=tmp_path, capture_output=True, text=True, timeout=30)
    assert run.returncode == 0, run.stderr
    return set(json.loads(run.stdout))


def test_background_launcher_does_not_load_the_server_in_the_parent(tmp_path):
    modules = loaded(tmp_path, """
        import contextlib
        import io
        from freehand import cli, daemon

        daemon.ensure = lambda folder: {"reused": True}
        with contextlib.redirect_stdout(io.StringIO()) as output:
            assert cli.main(["web", "--background"]) == 0
        assert json.loads(output.getvalue()) == {"reused": True}
    """)
    assert modules.isdisjoint({"freehand.server", "freehand.control", "prompt_toolkit", "rich.markdown"})


def test_session_navigation_and_shell_do_not_load_terminal_renderers(tmp_path):
    modules = loaded(tmp_path, """
        from pathlib import Path
        from freehand import server, session

        session.save_setting("auth", "none")
        session.save_setting("api_base", "http://127.0.0.1:1")
        hub = server.Hub(Path.cwd())
        start = hub.overview(None, include_choices=True)
        assert start["model"] and start["models_scope"]
        chat = hub.create(None)
        assert chat.state()["models_scope"] == start["models_scope"]
        chat.shell("printf noic", share=False)
        assert hub.overview(None)["models_scope"] == start["models_scope"]
    """)
    assert modules.isdisjoint({"freehand.tui", "prompt_toolkit", "rich", "markdown_it"})


def test_browsing_models_does_not_load_terminal_renderers(tmp_path):
    modules = loaded(tmp_path, """
        from pathlib import Path
        from freehand import connections, session
        from freehand.runtime import auth

        auth.list_models = lambda key, base: [{"slug": "tiny"}]
        cfg = {"api_base": "http://127.0.0.1:1", "provider": "openai-chat", "model": "tiny", "auth": "none"}
        session.save_setting("connections", {"sample": {"name": "Example", "config": cfg}})
        found = connections.models({"id": "sample"}, Path.cwd())
        assert found["models"] == ["tiny"]
    """)
    assert modules.isdisjoint({"freehand.tui", "prompt_toolkit", "rich", "markdown_it"})


def print_dependencies(tmp_path, options):
    return loaded(tmp_path, f"""
        import contextlib
        import io
        from freehand import cli, session
        from freehand.runtime.agent import Agent

        def run(agent):
            agent.load_config()
            agent.observer("model_call", {{"turn": 1}})
            agent.meta.update(status="completed", finish_summary="ok")
            return 0

        Agent.run = run
        session.save_setting("auth", "none")
        session.save_setting("api_base", "http://127.0.0.1:1")
        with contextlib.redirect_stdout(io.StringIO()) as output, contextlib.redirect_stderr(io.StringIO()):
            assert cli.main(["-p", "hi", *{options!r}]) == 0
        if "--json" in {options!r}:
            assert [json.loads(line)["type"] for line in output.getvalue().splitlines()] == [
                "session", "model_call", "result"]
        else:
            assert output.getvalue() == "ok\\n"
    """)


def test_print_does_not_start_the_interactive_terminal(tmp_path):
    assert print_dependencies(tmp_path, []).isdisjoint({"freehand.tui", "prompt_toolkit"})


def test_json_does_not_start_any_terminal_renderer(tmp_path):
    assert print_dependencies(tmp_path, ["--json"]).isdisjoint({"prompt_toolkit", "rich", "markdown_it"})


def test_shared_session_needs_no_full_screen_terminal(tmp_path):
    modules = loaded(tmp_path, """
        from pathlib import Path
        from freehand import cli, daemon, live, session

        d = session.create(Path.cwd(), interactive=True)
        sys.stdin.isatty = lambda: True
        daemon.read_state = lambda: None
        live.run = lambda directory, first, state: 23 if directory == d else 42
        assert cli.main(["--live", "--resume", d.name]) == 23
        assert live.local_only("/diff")
        assert live.local_only("/branch")
        assert not live.local_only("/review")
    """)
    assert modules.isdisjoint({"prompt_toolkit", "rich", "markdown_it"})


@pytest.mark.parametrize("entry", ["module", "script", "desktop"])
def test_version_reads_only_package_metadata(tmp_path, entry):
    bundle = Path(__file__).resolve().parents[1] / "desktop/bundle_entry.py"
    modules = loaded(tmp_path, f"""
        import contextlib
        import io
        import runpy
        from freehand import DISPLAY_NAME, __version__

        sys.argv = ["noic", "--version"]
        with contextlib.redirect_stdout(io.StringIO()) as out:
            try:
                if {entry!r} == "desktop":
                    runpy.run_path({str(bundle)!r}, run_name="__main__")
                elif {entry!r} == "module":
                    runpy.run_module("freehand", run_name="__main__")
                else:
                    from importlib.metadata import distribution
                    script, = (p for p in distribution("noic-ai").entry_points
                               if p.name == "noic" and p.group == "console_scripts")
                    sys.exit(script.load()())
            except SystemExit as exc:
                assert exc.code == 0
            else:
                raise AssertionError("version check did not exit")
        assert out.getvalue() == DISPLAY_NAME + " " + __version__ + "\\n"
    """)
    assert modules.isdisjoint({"freehand.cli", "freehand.runtime.agent", "freehand.runtime.auth",
                               "freehand.runtime.providers", "freehand.server", "prompt_toolkit", "rich"})
