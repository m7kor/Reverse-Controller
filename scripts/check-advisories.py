"""Check the actual Windows graph against OSV. No application code is executed."""
import json
from pathlib import Path
import subprocess
import urllib.request

ROOT = Path(__file__).resolve().parent.parent
meta = json.loads(subprocess.check_output([
    "cargo", "metadata", "--locked", "--format-version", "1",
    "--filter-platform", "x86_64-pc-windows-msvc",
], cwd=ROOT))
resolved = {n["id"] for n in meta["resolve"]["nodes"]}
packages = [p for p in meta["packages"] if p["id"] in resolved and p["source"]]
queries = [{"package": {"name": p["name"], "ecosystem": "crates.io"}, "version": p["version"]} for p in packages]
request = urllib.request.Request("https://api.osv.dev/v1/querybatch",
    data=json.dumps({"queries": queries}).encode(), headers={"Content-Type": "application/json"})
with urllib.request.urlopen(request, timeout=60) as response:
    results = json.load(response)["results"]
# The Windows graph has no accepted advisory exceptions. A new result fails CI.
blocked = []
for package, result in zip(packages, results):
    for advisory in result.get("vulns", []):
        identifier = advisory["id"]
        print(f'{package["name"]} {package["version"]}: {identifier}: REVIEW REQUIRED')
        blocked.append(identifier)
if blocked:
    raise SystemExit("Unreviewed advisories: " + ", ".join(sorted(set(blocked))))
