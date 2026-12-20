"""Measure dependencies instead of wall time so startup checks also work on busy CI machines."""
import json
import subprocess
import sys
import textwrap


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
