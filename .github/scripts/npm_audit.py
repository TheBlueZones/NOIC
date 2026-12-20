"""Run npm audit for desktop/ and fail on every moderate or worse advisory except reviewed exceptions.

npm has no way to accept a single advisory, so `npm audit --audit-level=moderate` turns one over-broad advisory
range into a red CI for every pull request. Each exception names the exact installed versions that were reviewed,
and expires so that it is looked at again. Standard library only.
"""
import datetime
import json
from pathlib import Path
import subprocess
import sys

LEVELS = {'info': 0, 'low': 1, 'moderate': 2, 'high': 3, 'critical': 4}

ACCEPTED = {
    # The flaw is in glob 9+'s Ignore class (src/ignore.ts, `slashRoot`). glob 7 matches `ignore` patterns with
    # minimatch against relative paths and has no such code, but the advisory range is "<= 14.0.5" and no 7.x fix
    # exists. glob 7.2.3 reaches us only through electron-builder 26 (@electron/asar 3, rimraf 2), whose callback
    # API rules out overriding it with glob 14.
    'GHSA-c6wh-w8c3-cv3g': {'package': 'glob', 'versions': {'7.2.3'}, 'severity': 'moderate',
                           'expires': '2027-02-28'},
}


def advisories(report):
    """Yield (id, package, severity) for each advisory, skipping entries that only depend on a vulnerable package."""
    for name, entry in (report.get('vulnerabilities') or {}).items():
        for via in entry.get('via') or []:
            if isinstance(via, dict):
                ident = str(via.get('url', '')).rstrip('/').rsplit('/', 1)[-1] or str(via.get('source', ''))
                yield ident, via.get('name') or name, via.get('severity') or entry.get('severity')


def installations(lock, package):
    for path, meta in (lock.get('packages') or {}).items():
        if path and path.rsplit('node_modules/', 1)[-1] == package:
            yield meta


def installed(lock, package):
    return {meta.get('version') for meta in installations(lock, package)}


def complete(entries):
    """npm lists dependents as strings. Every chain, including cycles, needs a real advisory at its source."""
    if not isinstance(entries, dict):
        return False
    links = {key: [] for key in entries}
    direct = set()
    for name, entry in entries.items():
        via = entry.get('via') if isinstance(entry, dict) else None
        if not isinstance(via, list) or not via:
            return False
        for source in via:
            if isinstance(source, str) and source in entries:
                links[source].append(name)
            elif isinstance(source, dict):
                severity = source.get('severity') or entry.get('severity')
                if (not isinstance(severity, str) or severity not in LEVELS
                        or not isinstance(source.get('name', name), str)):
                    return False
                direct.add(name)
            else:
                return False
    # app-builder-lib and its packaging helpers can legitimately point at one another.
    todo = list(direct)
    while todo:
        for parent in links[todo.pop()]:
            if parent not in direct:
                direct.add(parent)
                todo.append(parent)
    return len(direct) == len(entries)


def problems(report, lock, today, level='moderate'):
    if not isinstance(report, dict) or 'error' in report or 'vulnerabilities' not in report:
        return ['npm audit did not return a report: %s' % json.dumps(report)[:500]]
    if not complete(report['vulnerabilities']):
        return ['npm audit returned incomplete advisory details']
    out = []
    for ident, package, severity in sorted(set(advisories(report))):
        if LEVELS.get(severity, 4) < LEVELS[level]:
            continue
        rule = ACCEPTED.get(ident)
        if rule is None or rule['package'] != package:
            out.append('%s (%s, %s) is not an accepted exception' % (ident, package, severity))
            continue
        if today > datetime.date.fromisoformat(rule['expires']):
            out.append('%s (%s): the exception expired on %s; review it again' % (ident, package, rule['expires']))
            continue
        packages = list(installations(lock, package))
        if not packages or any(meta.get('dev') is not True for meta in packages):
            out.append('%s (%s): exception requires exclusively build-time installations' % (ident, package))
            continue
        if severity != rule['severity']:
            out.append('%s (%s): severity changed to %s; review the exception' % (ident, package, severity))
            continue
        extra = installed(lock, package) - rule['versions']
        if extra:
            out.append('%s (%s): installed %s was not reviewed for this exception' % (
                ident, package, ', '.join(sorted(map(str, extra)))))
    return out


def main(cwd='.'):
    run = subprocess.run(['npm', 'audit', '--json'], cwd=cwd, capture_output=True, text=True)
    try:
        report = json.loads(run.stdout)
    except ValueError:
        report = {'error': run.stderr.strip() or run.stdout.strip()}
    lock = json.loads((Path(cwd) / 'package-lock.json').read_text())
    found = problems(report, lock, datetime.date.today())
    for line in found:
        print('npm audit: ' + line, file=sys.stderr)
    if not found:
        accepted = sorted({i for i, _, severity in advisories(report) if LEVELS[severity] >= LEVELS['moderate']})
        print('npm audit: no unreviewed advisories' + (' (accepted: %s)' % ', '.join(accepted) if accepted else ''))
    return 1 if found else 0


if __name__ == '__main__':
    sys.exit(main())
