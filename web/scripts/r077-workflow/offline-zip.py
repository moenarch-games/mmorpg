"""Write a ZIP from the explicitly selected, run-owned artifact paths."""
import json
import sys
import zipfile
from pathlib import Path

root, target, names = sys.argv[1:]
with zipfile.ZipFile(target, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=3, allowZip64=True) as archive:
    for name in json.loads(names):
        archive.write(Path(root) / name, name)
