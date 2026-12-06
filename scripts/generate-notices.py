"""Rebuild dependency/font notices from the locked Windows dependency graph."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parent.parent
DEST = ROOT / "assets" / "THIRD-PARTY-NOTICES.txt"


def generate():
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", "x86_64-pc-windows-msvc",
    ], cwd=ROOT))
    resolved = {n["id"] for n in metadata["resolve"]["nodes"]}
    packages = sorted((p for p in metadata["packages"] if p["id"] in resolved
                       and p["source"] is not None), key=lambda p: (p["name"], p["version"]))
    lock_hash = hashlib.sha256((ROOT / "Cargo.lock").read_bytes().replace(b"\r\n", b"\n")).hexdigest()
    sections = ["THIRD-PARTY NOTICES — Reverse Controller\n",
                f"Cargo.lock SHA256 (LF): {lock_hash}\n",
                "Windows x64 default-feature dependency graph, including build dependencies.\n"
                "Dependencies and bundled fonts retain their own licenses. Windows system fonts are not redistributed.\n"]
    missing = []
    vendored = json.loads((ROOT / "assets" / "license-texts.json").read_text(encoding="utf-8"))
    for package in packages:
        directory = Path(package["manifest_path"]).parent
        candidates = []
        for path in directory.rglob("*"):
            if not path.is_file():
                continue
            name = path.name.lower()
            if (name.startswith(("license", "copying", "copyright", "notice"))
                    or "license" in name or name in ("ofl.txt", "ufl.txt", "hack-regular.txt")):
                if path.suffix.lower() not in (".rs", ".py", ".js", ".json", ".toml"):
                    candidates.append(path)
        if package.get("license_file"):
            candidate = directory / package["license_file"]
            if candidate.is_file() and candidate not in candidates:
                candidates.append(candidate)
        package_key = f'{package["name"]} {package["version"]}'
        fallback = vendored["texts"].get(package_key)
        if not candidates and not fallback:
            missing.append(f'{package["name"]} {package["version"]}')
        sections.append("\n" + "=" * 78 + f'\n{package["name"]} {package["version"]}\n'
                        f'License expression: {package.get("license") or "see license file"}\n'
                        f'Source: {package.get("repository") or package["source"]}\n')
        if not candidates and fallback:
            origin = vendored.get("origins", {}).get(package_key, vendored["origin"])
            sections.append(f'Vendored text from {origin}\n{fallback}\n')
        for path in sorted(candidates):
            text = path.read_text(encoding="utf-8-sig")
            sections.append(f"\n--- {path.relative_to(directory).as_posix()} ---\n{text}\n")
    if missing:
        raise SystemExit("License text missing; do not package: " + ", ".join(missing))
    return "".join(sections).replace("\r\n", "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    content = generate()
    if args.check:
        if not DEST.exists() or DEST.read_text(encoding="utf-8") != content:
            raise SystemExit("Notices are stale: run python scripts/generate-notices.py")
    else:
        DEST.write_text(content, encoding="utf-8", newline="\n")
