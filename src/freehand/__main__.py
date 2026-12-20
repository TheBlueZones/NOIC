"""Shared entry point for the console script, python -m freehand and the bundled CLI."""
import sys


def main() -> int:
    # Install checks need only the package version, even if the shell or provider stack cannot load.
    if sys.argv[1:] == ["--version"]:
        from freehand import DISPLAY_NAME, __version__
        print(f"{DISPLAY_NAME} {__version__}")
        return 0

    from freehand.cli import main as run
    return run()


if __name__ == "__main__":
    raise SystemExit(main())
