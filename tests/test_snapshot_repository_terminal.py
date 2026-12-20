"""A refused restore is an actionable terminal message, not an exception out of the REPL."""
import io

import pytest
from rich.console import Console

from freehand import ui
from test_server import project as project_fixture
from test_snapshot_repositories import contents
from test_snapshot_repository_api import nested_turn

project = project_fixture


@pytest.mark.parametrize("action", ["undo", "rewind"])
def test_terminal_reports_the_protected_repository_without_exiting(project, monkeypatch, action):
    c = nested_turn(project)
    output = io.StringIO()
    app = ui.Interactive(c.dir, c.cwd, console=Console(file=output, width=160, force_terminal=False))
    choices = iter([1] if action == "undo" else [0, 0])
    monkeypatch.setattr(app, "select", lambda *args, **kwargs: next(choices))
    app.save_messages([{**record, "time": app.snaps.entries()[0]["time"]}
                       for record in app.messages()])
    before, entries = contents(c.cwd), app.snaps.entries()
    transcript, messages, notes = list(app.agent.items), app.messages(), list(app.agent.notes)
    getattr(app, action)()
    text = " ".join(output.getvalue().split())
    assert "nested Git repository at tools/helper" in text
    assert "No files were changed; checkpoints were kept" in text
    assert "Undone:" not in text and "Rewound to before" not in text
    assert contents(c.cwd) == before and app.snaps.entries() == entries
    assert app.agent.items == transcript and app.messages() == messages and app.agent.notes == notes
    assert app.agent.meta["model_calls"] == 0


@pytest.mark.parametrize("action", ["undo", "rewind"])
def test_terminal_checks_the_version_presented_even_if_an_overwrite_was_confirmed(project, monkeypatch, action):
    from test_rewind_preview import conversation, finish, message
    c = conversation(project)
    file = c.cwd / "local.txt"
    file.write_text("original\n")
    commit = message(c, "Edit")
    file.write_text("turn\n")
    finish(c, commit)
    file.write_text("later\n")
    output = io.StringIO()
    app = ui.Interactive(c.dir, c.cwd, console=Console(file=output, width=160, force_terminal=False))
    app.save_messages([{**record, "time": app.snaps.entries()[0]["time"]} for record in app.messages()])
    before = app.snaps.entries()
    choices = iter([1] if action == "undo" else [0, 0])

    def confirm(title, *args, **kwargs):
        if title == "Overwrite those changes too?":
            file.write_text("another editor\n")
            return 1
        return next(choices)

    monkeypatch.setattr(app, "select", confirm)
    getattr(app, action)()
    assert "changed since" in " ".join(output.getvalue().split())
    assert file.read_text() == "another editor\n"
    assert app.snaps.entries() == before and not app.agent.notes
