"""Build a local plugin ZIP with the installed SDK, without downloading dependencies or installing it."""
import os
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile


ROOT = Path(__file__).resolve().parent
IDE = Path(os.getenv('IDEA_HOME', '/Applications/IntelliJ IDEA.app/Contents'))
BIN = IDE / 'jbr/Contents/Home/bin'
LIB = str(IDE / 'lib/*')
OUT = ROOT.parent / 'build'


def build():
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        work = Path(tmp)
        classes = work / 'classes'
        test = work / 'test'
        javac = [BIN / 'javac', '-proc:none', '--release', '21', '-encoding', 'UTF-8', '-Xlint:deprecation']
        subprocess.run([*javac, '-cp', LIB, '-d', classes, *sorted((ROOT / 'src').rglob('*.java'))], check=True)
        subprocess.run([*javac, '-cp', f'{classes}:{LIB}', '-d', test, ROOT / 'test/WorkflowTest.java'], check=True)
        jar = work / 'noic.jar'
        with ZipFile(jar, 'w', ZIP_DEFLATED) as archive:
            for base in [classes, ROOT / 'resources']:
                for file in sorted(base.rglob('*')):
                    if file.is_file():
                        archive.write(file, file.relative_to(base))
        # Exercise the actual jar, not loose classes that might be missing from the distribution.
        runner = [BIN / 'java', '-ea', '-cp', f'{jar}:{test}:{LIB}', 'app.noic.idea.WorkflowTest']
        subprocess.run(runner, check=True)
        with ZipFile(work / 'NOIC-IDEA.zip', 'w', ZIP_DEFLATED) as archive:
            archive.write(jar, 'noic/lib/noic.jar')
        (work / 'NOIC-IDEA.zip').replace(OUT / 'NOIC-IDEA.zip')
    print('Built build/NOIC-IDEA.zip')


if __name__ == '__main__':
    build()
