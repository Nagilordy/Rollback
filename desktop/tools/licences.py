#!/usr/bin/env python3
"""Writes the licence texts of every crate in the PC app into one file, which ships with it.

    python3 desktop/tools/licences.py OUT.txt
"""
import json, os, subprocess, sys

here = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
out = subprocess.run(['cargo', 'metadata', '--locked', '--format-version', '1'], cwd=here, check=True, capture_output=True, text=True, encoding='utf-8').stdout
texts = {}  # the same text only once, with every crate it belongs to
missing = []
for p in sorted(json.loads(out)['packages'], key=lambda p: p['name']):
    if p['name'] == 'rollback':
        continue
    folder = os.path.dirname(p['manifest_path'])
    name = f"{p['name']} {p['version']} ({p['license']})"
    files = [f for f in sorted(os.listdir(folder)) if f.upper().startswith(('LICENSE', 'LICENCE', 'COPYING', 'NOTICE', 'COPYRIGHT')) and os.path.isfile(os.path.join(folder, f))]
    if not files:
        missing.append(f"{name} {p.get('repository') or ''}")
    for f in files:
        with open(os.path.join(folder, f), encoding='utf-8', errors='replace') as t:
            texts.setdefault(t.read().strip(), []).append(name)
with open(sys.argv[1], 'w', encoding='utf-8') as f:
    f.write('Rollback for the PC is built with these Rust crates.\n')
    for text, names in texts.items():
        f.write('\n' + '=' * 80 + '\n' + '\n'.join(names) + '\n' + '-' * 80 + '\n' + text + '\n')
    f.write('\n' + '=' * 80 + '\nThese name their licence without including its text:\n' + '\n'.join(missing) + '\n')
print(f'{len(texts)} licence texts, {len(missing)} crates without one')
