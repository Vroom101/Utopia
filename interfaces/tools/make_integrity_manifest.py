"""Write interfaces/INTEGRITY_MANIFEST.json: SHA-256 of authoritative files.

Run from the repository root: py -3.13 interfaces/tools/make_integrity_manifest.py
The manifest never hashes itself or WAVE0_GATE_REPORT.md (which quotes the manifest digest).
Verification is done independently by interfaces/tools/verify_integrity_manifest.mjs.
"""
import hashlib, json, os

ROOT = "."
INCLUDE_DIRS = ["schemas", "interfaces", "fixtures", "docs", "tests", "contracts"]
INCLUDE_FILES = ["GLOSSARY.md", "TOOLCHAIN.md", "rust-toolchain.toml"]
SKIP_DIRS = {"node_modules", "__pycache__", "out", "cache", ".pnpm-store", ".cache", ".state", ".scratch"}
SKIP_FILES = {"interfaces/INTEGRITY_MANIFEST.json", "interfaces/WAVE0_GATE_REPORT.md", "tests/schema/pnpm-lock.yaml"}

def collect():
    paths = list(INCLUDE_FILES)
    for top in INCLUDE_DIRS:
        for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, top)):
            dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
            for name in sorted(filenames):
                paths.append(os.path.relpath(os.path.join(dirpath, name), ROOT).replace(os.sep, "/"))
    return sorted(p for p in set(paths) if p not in SKIP_FILES)

def main():
    entries = {}
    for p in collect():
        with open(p, "rb") as fh:
            entries[p] = hashlib.sha256(fh.read()).hexdigest()
    manifest = {"schemaVersion": "0.8", "algorithm": "sha256", "fileCount": len(entries), "files": entries}
    with open("interfaces/INTEGRITY_MANIFEST.json", "w", encoding="utf-8", newline="\n") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
        fh.write("\n")
    print(len(entries), "files")

main()
