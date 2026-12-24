#!/usr/bin/env python3
"""Keeps what works working: says no when a change loses something it shouldn't.

    python3 desktop/tools/guard.py           check (part of ./check.sh and of desktop.yml)
    python3 desktop/tools/guard.py --add     add new tests to desktop/promises.txt

Every automated test is a promise, and desktop/promises.txt lists them all. A test can't be deleted,
renamed or skipped unnoticed: its line has to stay, or move to "gone" with a reason:

    gone api::tests::old_name: why, and that the user agreed
"""
import os, re, subprocess, sys

ROOT = os.path.realpath(os.path.join(os.path.dirname(os.path.realpath(__file__)), '..', '..'))
LIST = 'desktop/promises.txt'
problems = []


def read(path):
    with open(os.path.join(ROOT, path), encoding='utf-8') as f:
        return f.read()


def run(*args, cwd='.'):
    r = subprocess.run(args, cwd=os.path.join(ROOT, cwd), capture_output=True, text=True, encoding='utf-8')
    if r.returncode:
        sys.exit(f'{" ".join(args)} failed:\n{r.stderr[-3000:]}')
    return r.stdout


def tests(features, *more):
    out = run('cargo', 'test', '--locked', '--profile', 'quick', *features, '--', '--list', *more, cwd='desktop')
    return set(re.findall(r'^(\S+): test$', out, re.M))


def parse(text):
    """The promises (test -> apps it runs in) and the ones given up (test -> reason)."""
    kept, gone = {}, {}
    for line in text.splitlines():
        if m := re.fullmatch(r'gone (\S+): *(.*)', line):
            gone[m[1]] = m[2]
        elif m := re.fullmatch(r'(both|pc|big) (\S+)', line):
            kept[m[2]] = m[1]
    return kept, gone


def compare(kept, gone, pc, big, ignored, ever):
    """What's wrong with the tests, compared with the list and with every name it ever had."""
    out = []
    for name, app in kept.items():
        for label, there, needed in (('PC app', pc, app != 'big'), ('Big Picture', big, app != 'pc')):
            if needed and name not in there:
                out.append(f'The test {name} is missing from the {label}: something that worked is no longer checked')
    out += [f'The test {n} is skipped (#[ignore])' for n in sorted(ignored)]
    out += [f'The test {n} was taken off {LIST}: put it back, or write "gone {n}: reason"' for n in sorted(ever - set(kept) - set(gone))]
    out += [f'"gone {n}" needs a reason' for n, why in gone.items() if len(why) < 10]
    out += [f'New test {n}: run guard.py --add, so it stays' for n in sorted((pc | big) - set(kept))]
    return out


def ever_promised():
    """Every test the list had in any earlier commit."""
    log = run('git', 'log', '-p', '--format=', '--', LIST)
    return {m for m in re.findall(r'^\+(?:both|pc|big) (\S+)$', log, re.M)}


def must(path, *texts):
    try:
        have = read(path)
    except FileNotFoundError:
        problems.append(f'{path} is gone')
        return
    problems.extend(f'{path} no longer has: {t}' for t in texts if t not in have)


def project():
    # Dolby Vision 5 is pink and green without the conversion step: every build has to check for it.
    must('packaging/linux/build-lgpl-libmpv.sh', '--enable-libplacebo', 'CONFIG_LIBPLACEBO_FILTER 1')
    must('packaging/windows/build-lgpl-libmpv.sh', '--enable-libplacebo')
    must('packaging/linux/pack-desktop.sh', 'GPU filters from libplacebo', '--check-engine', 'Must not ship')
    must('.github/workflows/desktop.yml', 'GPU filters from libplacebo', '--check-engine', 'Must not ship', '--check-server',
         'cargo test --locked --profile quick --features bigpicture', 'tools/guard.py')
    # Big Picture stays out of the PC app, and each has its own settings.
    if 'gilrs' in run('cargo', 'tree', '--locked', '-e', 'normal', cwd='desktop'):
        problems.append('The PC app now contains the controller part of Big Picture')
    must('desktop/src/store.rs', '"RollbackBigPicture"', '"RollbackPC"', '"rollback-bigpicture"', '"rollback-pc"')
    must('CHANGELOG.md', '# Changelog')
    must('docs/TESTING.md', *(f'| D{n} |' for n in range(2, 12)))


def main():
    pc, big = tests([]), tests(['--features', 'bigpicture'])
    if len(sys.argv) > 1 and sys.argv[1] == '--add':
        have = read(LIST) if os.path.exists(os.path.join(ROOT, LIST)) else ''
        kept, _ = parse(have)
        new = sorted((pc | big) - set(kept))
        with open(os.path.join(ROOT, LIST), 'a', encoding='utf-8') as f:
            f.writelines(f'{"both" if n in pc and n in big else "pc" if n in pc else "big"} {n}\n' for n in new)
        print(f'{len(new)} added')
        return
    kept, gone = parse(read(LIST))
    ignored = tests([], '--ignored') | tests(['--features', 'bigpicture'], '--ignored')
    problems.extend(compare(kept, gone, pc, big, ignored, ever_promised()))
    project()
    for p in problems:
        print('✗', p)
    if problems:
        sys.exit(1)
    print(f'ok: all {len(kept)} promises are there')


if __name__ == '__main__':
    main()
