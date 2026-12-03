"""Write interfaces/INTEGRITY_MANIFEST_V4.json, the implementation snapshot, successor to INTEGRITY_MANIFEST.json, INTEGRITY_MANIFEST_V2.json and INTEGRITY_MANIFEST_V3.json (all retained).

Run from the repository root: python -B interfaces/tools/make_integrity_manifest_v4.py
The historical manifest and its scripts are preserved unchanged. The successor adds project-owned
build configuration and dependency lockfiles, and the Rust workspace sources.
It never hashes itself or WAVE0_GATE_REPORT.md. Independent check: verify_integrity_manifest_v4.mjs.
"""
import hashlib, json, os

ROOT = "."
INCLUDE_DIRS = ["schemas", "interfaces", "fixtures", "docs", "tests", "contracts", "crates", "apps", "packages", ".cargo"]
INCLUDE_FILES = ["GLOSSARY.md", "TOOLCHAIN.md", "rust-toolchain.toml", ".gitignore", "Cargo.toml", "Cargo.lock"]
SKIP_DIRS = {"node_modules", "__pycache__", "out", "cache", "dist", ".pnpm-store", ".cache", ".state", ".scratch", "target"}
SKIP_FILES = {"interfaces/INTEGRITY_MANIFEST_V4.json", "interfaces/WAVE0_GATE_REPORT.md"}

def collect():
    paths = [p for p in INCLUDE_FILES if os.path.isfile(p)]
    for top in INCLUDE_DIRS:
        if not os.path.isdir(top):
            continue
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
    with open("interfaces/INTEGRITY_MANIFEST_V4.json", "w", encoding="utf-8", newline="\n") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
        fh.write("\n")
    print(len(entries), "files")

main()
