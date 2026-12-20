#!/bin/sh
# Build on each target OS/architecture. Never copy a developer's home, settings or credentials into the bundle.
set -eu
cd "$(dirname "$0")/../.."
# setuptools registers a packaging hook at every CLI launch. Only the build needs it.
uv run --locked --group bundle pyinstaller --noconfirm --clean --onedir --name noic \
  --exclude-module setuptools \
  --distpath desktop/runtime --workpath desktop/.pyinstaller --specpath desktop/.pyinstaller \
  --collect-all freehand --collect-all anthropic --collect-all prompt_toolkit --collect-all rich \
  --hidden-import freehand.terminal_child --hidden-import freehand.__main__ desktop/bundle_entry.py
profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
NOIC_HOME="$profile" desktop/runtime/noic/noic --version
NOIC_HOME="$profile" desktop/runtime/noic/noic --help >/dev/null
