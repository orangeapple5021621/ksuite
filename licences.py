"""licences.py OUT [TARGET PROGRAM...]: collects the licences of all the code by other people that the suite is made of."""
import collections
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent
TARGET, *PROGRAMS = sys.argv[2:] or ['x86_64-pc-windows-msvc']
NAMES = re.compile(r'^(licen[cs]e|copying|notice|copyright|unlicense)', re.I)

metadata = subprocess.run(['cargo', 'metadata', '--format-version', '1', '--filter-platform', TARGET], cwd=ROOT, stdout=subprocess.PIPE, check=True)
metadata = json.loads(metadata.stdout)
packages = {package['id']: package for package in metadata['packages']}
# The browser is built by itself, with the engine.
SHIPPED = set(PROGRAMS) or {packages[id]['name'] for id in metadata['workspace_default_members']} | {'tangerine'}
needs = {node['id']: [d['pkg'] for d in node['deps'] if any(kind['kind'] is None for kind in d['dep_kinds'])] for node in metadata['resolve']['nodes']}

# What only helps while building does not end up in the programs.
found, open_ = set(), [id for id, package in packages.items() if package['name'] in SHIPPED and package['source'] is None]
while open_:
    id = open_.pop()
    if id not in found:
        found.add(id)
        open_ += needs[id]

texts, bare = collections.defaultdict(list), []
for package in sorted((packages[id] for id in found if packages[id]['source']), key=lambda package: package['name']):
    title = f"{package['name']} {package['version']} ({package['license']}) {package['repository'] or 'https://crates.io/crates/' + package['name']}"
    folder = pathlib.Path(package['manifest_path']).parent
    files = [file for file in sorted(folder.iterdir()) if file.is_file() and NAMES.match(file.name)]
    # Whoever offers a choice is used under the shorter licence.
    if len(files) > 1 and ' OR ' in package['license'].replace('/', ' OR ') and ' AND ' not in package['license']:
        files = [file for file in files if 'apache' not in file.name.lower()] or files
    if not files:
        bare.append(title)
    for file in files:
        texts[file.read_text(encoding='utf-8', errors='replace').strip().replace('\r\n', '\n')].append(title)

if 'kcord' in SHIPPED:
    texts[(ROOT / 'kcord/plugins/LICENSE-Akeno').read_text(encoding='utf-8').strip()].append("Akeno (MIT): the interface for Kcord's plugins, its two examples, and the colours of its looks")

rule = '\n\n' + '-' * 100 + '\n'
about = 'K Suite is made with code by other people. These are its parts, with their licences and where to find their source.'
if 'tangerine' in SHIPPED:
    about += '\nTangerine also has a folder "Licences" for its engine and its blocker, and "console" has one for its two files.'
parts = [(ROOT / 'LICENSE').read_text(encoding='utf-8').strip(), about]
parts += ['\n'.join(titles) + '\n\n' + text for text, titles in sorted(texts.items(), key=lambda item: item[1][0])]
if bare:
    parts.append('Without a text of their own, under the licence that is named:\n\n' + '\n'.join(bare))
pathlib.Path(sys.argv[1]).write_text(rule.join(parts) + '\n', encoding='utf-8')
print(f'{len(found)} packages, {len(texts)} texts, {len(bare)} without a text')
