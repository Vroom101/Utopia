"""Write interfaces/INTEGRITY_MANIFEST_V5.json, the implementation snapshot, successor to INTEGRITY_MANIFEST.json, INTEGRITY_MANIFEST_V2.json, INTEGRITY_MANIFEST_V3.json and INTEGRITY_MANIFEST_V4.json (all retained).

Run from the repository root: python -B interfaces/tools/make_integrity_manifest_v5.py
The snapshot hashes the four retained historical manifests and the project-owned sources,
build configuration and dependency lockfiles.
It never hashes itself or WAVE0_GATE_REPORT.md. Independent check: verify_integrity_manifest_v5.mjs.
"""
import hashlib, json, os

ROOT = "."
INCLUDE_DIRS = ["schemas", "interfaces", "fixtures", "docs", "tests", "contracts", "crates", "apps", "packages", ".cargo", "experiments"]
INCLUDE_FILES = ["GLOSSARY.md", "TOOLCHAIN.md", "rust-toolchain.toml", ".gitignore", "Cargo.toml", "Cargo.lock"]
SKIP_DIRS = {"target", "node_modules", "dist", "out", "cache"}
SKIP_FILES = {"interfaces/INTEGRITY_MANIFEST_V5.json", "interfaces/WAVE0_GATE_REPORT.md"}

EXCLUDED_PATHS = ["apps/viewer-prototype", "experiments"]
EXCLUSION_NOTE = "These paths belong to a separate live session outside the AgentCapital baseline."

def collect():
    paths = [p for p in INCLUDE_FILES if os.path.isfile(p)]
    for top in INCLUDE_DIRS:
        if top in EXCLUDED_PATHS or not os.path.isdir(top):
            continue
        for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, top)):
            relative_dir = os.path.relpath(dirpath, ROOT).replace(os.sep, "/")
            dirnames[:] = sorted(
                d for d in dirnames
                if d not in SKIP_DIRS and f"{relative_dir}/{d}" not in EXCLUDED_PATHS
            )
            for name in sorted(filenames):
                paths.append(os.path.relpath(os.path.join(dirpath, name), ROOT).replace(os.sep, "/"))
    return sorted(p for p in set(paths) if p not in SKIP_FILES and p not in EXCLUDED_PATHS)

def main():
    entries = {}
    for p in collect():
        with open(p, "rb") as fh:
            entries[p] = hashlib.sha256(fh.read()).hexdigest()
    manifest = {
        "schemaVersion": "0.8", "algorithm": "sha256", "fileCount": len(entries), "files": entries,
        "excludedPaths": EXCLUDED_PATHS, "exclusionNote": EXCLUSION_NOTE,
    }
    with open("interfaces/INTEGRITY_MANIFEST_V5.json", "w", encoding="utf-8", newline="\n") as fh:
        json.dump(manifest, fh, indent=1, sort_keys=True)
        fh.write("\n")
    print(len(entries), "files")

main()
