"""Generate a local clangd database from cc-rs' actual profile compiler arguments."""
import json
import os
from pathlib import Path
import sys
import tempfile

root = Path.cwd()
out = root / 'target/lab/index'
out.mkdir(parents=True, exist_ok=True)
split = sys.argv.index('--sources')
compiler = sys.argv[1:split]
database = []
for filename in sys.argv[split + 1:]:
    source = Path(filename).absolute()
    database.append(dict(directory=str(root), file=str(source),
                         arguments=[*compiler, '-c', str(source)]))
with tempfile.NamedTemporaryFile(mode='w', dir=out, delete=False) as stream:
    json.dump(database, stream)
os.replace(stream.name, out / 'compile_commands.json')
