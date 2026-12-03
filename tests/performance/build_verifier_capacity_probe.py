"""Build a diagnostic copy of the original verifier with phase timers only."""

import argparse
import hashlib
import json
from pathlib import Path
import os
import shutil
import subprocess
import tempfile


REPO = Path(__file__).resolve().parents[2]


def replace_once(text, needle, replacement):
    if text.count(needle) != 1:
        raise ValueError(f'expected exactly one source location: {needle}')
    return text.replace(needle, replacement, 1)


def patch(root, name, replacements):
    path = root / name
    code = path.read_text(encoding='utf-8')
    for needle, replacement in replacements:
        code = replace_once(code, needle, replacement)
    path.write_text(code, encoding='utf-8', newline='\n')


def timed(statement, label):
    return (f'let phase_c_clock = std::time::Instant::now();\n    {statement}\n'
            f'    eprintln!("PHASEC {label} {{}}", phase_c_clock.elapsed().as_nanos());')


def instrument(root):
    patch(root, 'main.rs', [
        ('let response = match io::stdin().read_to_end(&mut request) {',
         timed('let read_result = io::stdin().read_to_end(&mut request);', 'request_read') + '\n    let response = match read_result {'),
    ])
    parse = 'let request = codec::parse_json(request).map_err(|error| error.code)?;'
    patch(root, 'lib.rs', [
        (parse, timed(parse, 'json_parse')),
        ('let bundle = files.iter().map(|(path, bytes)| {',
         'let phase_c_clock = std::time::Instant::now();\n        let bundle = files.iter().map(|(path, bytes)| {'),
        ('}).collect::<Result<EvidenceFiles>>()?;',
         '}).collect::<Result<EvidenceFiles>>()?;\n        eprintln!("PHASEC base64_decode {}", phase_c_clock.elapsed().as_nanos());'),
        ('return Ok(verify_offline(&bundle, anchor, inventory_anchor));',
         timed('let response = verify_offline(&bundle, anchor, inventory_anchor);', 'offline_total') + '\n        return Ok(response);'),
    ])
    patch(root, 'offline.rs', [
        ('let mut matches = Vec::new();', 'let mut phase_c_replay = 0;\n    let mut phase_c_aggregate = 0;\n    let mut matches = Vec::new();'),
        ('replay::verify_void_genesis(&ruleset, &projection, trace)?;',
         'let phase_c_clock = std::time::Instant::now();\n                replay::verify_void_genesis(&ruleset, &projection, trace)?;\n'
         '                phase_c_replay += phase_c_clock.elapsed().as_nanos();'),
        ('let score = replay::run(&ruleset, &projection, trace, &documents[0], &documents[1], &documents[2])?;',
         'let phase_c_clock = std::time::Instant::now();\n                '
         'let score = replay::run(&ruleset, &projection, trace, &documents[0], &documents[1], &documents[2])?;\n'
         '                phase_c_replay += phase_c_clock.elapsed().as_nanos();'),
        ('ledger_rows.entry(arm.root_sha256.clone())', 'let phase_c_clock = std::time::Instant::now();\n        ledger_rows.entry(arm.root_sha256.clone())'),
        ('    // Ledgers: rebuilt', '    eprintln!("PHASEC replay {}", phase_c_replay);\n    // Ledgers: rebuilt'),
        ('            })),\n        }\n    }\n\n    eprintln!("PHASEC replay',
         '            })),\n        }\n        phase_c_aggregate += phase_c_clock.elapsed().as_nanos();\n    }\n\n    eprintln!("PHASEC replay'),
        ('    for arm in &plan.arms {\n        check(ledgers', '    let phase_c_clock = std::time::Instant::now();\n    for arm in &plan.arms {\n        check(ledgers'),
        ('    // Inventory: every', '    phase_c_aggregate += phase_c_clock.elapsed().as_nanos();\n    '
         'eprintln!("PHASEC aggregation {}", phase_c_aggregate);\n\n    let phase_c_clock = std::time::Instant::now();\n    // Inventory: every'),
        ('    let verdict = if missing.is_empty()', '    eprintln!("PHASEC inventory {}", phase_c_clock.elapsed().as_nanos());\n    let verdict = if missing.is_empty()'),
    ])


def compile_probe(artifact_log, output):
    original = artifact_log.read_bytes()
    encoding = 'utf-16' if original.startswith(b'\xff\xfe') else 'utf-8-sig'
    artifacts = [json.loads(line) for line in original.decode(encoding).splitlines() if line.strip()]
    dependencies = {}
    search = {output.parent / 'deps'}
    for item in artifacts:
        if item.get('reason') != 'compiler-artifact':
            continue
        for name in item['filenames']:
            path = Path(name)
            if path.suffix in ('.rlib', '.rmeta', '.dll'):
                search.add(path.parent)
            if path.suffix == '.rlib':
                dependencies[item['target']['name']] = path
    rust_env = {k: v for k, v in os.environ.items() if not k.startswith('AGENTCAPITAL_BIN_')}
    args = ['rustc', '--edition=2024', '-C', 'opt-level=3', '-C', 'link-self-contained=yes']
    for item in sorted(search):
        args.extend(('-L', f'dependency={item}'))
    with tempfile.TemporaryDirectory(prefix='probe-source-', dir=artifact_log.parent) as temporary:
        root = Path(temporary)
        shutil.copytree(REPO / 'crates/verifier/src', root, dirs_exist_ok=True)
        instrument(root)
        library = root / 'libverifier.rlib'
        link_library = [*args, '--crate-type=rlib', '--crate-name=verifier', str(root / 'lib.rs'), '-o', str(library)]
        for dep in ('canonical_codec', 'shared_schema', 'alloy_primitives', 'hex', 'serde_json'):
            link_library.extend(('--extern', f'{dep}={dependencies[dep]}'))
        subprocess.run(link_library, env=rust_env, cwd=REPO, check=True, timeout=180)
        subprocess.run([*args, '--crate-name=verifier_capacity_probe', str(root / 'main.rs'), '-o', str(output),
                        '--extern', f'verifier={library}', '--extern', f'serde_json={dependencies["serde_json"]}'],
                       env=rust_env, cwd=REPO, check=True, timeout=180)
    print(f'{output} SHA-256 {hashlib.sha256(output.read_bytes()).hexdigest()}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('artifact_log', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    compile_probe(args.artifact_log.resolve(strict=True), args.output.resolve())
