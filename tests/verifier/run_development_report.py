"""Run the identity-bound verifier under its Windows job cap and assemble Section 7."""

import argparse
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'performance'))
from verify_bounded_capacity import check_host, run
from check_formal_preregistration import PLAN, canonical, typed
from development_telemetry import extract

WORKSPACE = HERE.parents[2]
HEX = re.compile(r'[a-f0-9]{64}')
SYNTHETIC_MODE = 'SYNTHETIC_FORMAL_TEST_ONLY'
SYNTHETIC_PLAN = 'bce59f268a4f5aaecfb7463aa5e6f4e61fc1bb8da6169e29a27cc71f3bad2a53'


def file_sha(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def read_json(path):
    return json.loads(path.read_bytes())


def pinned(record):
    path = WORKSPACE / record['path']
    if file_sha(path) != record['sha256'] or path.stat().st_size != record['bytes']:
        raise ValueError(f'IDENTITY_MISMATCH {path}')
    return path


def checked_files(root, rows):
    expected = {row['path']: row for row in rows}
    if len(rows) != len(expected) or list(expected) != sorted(expected):
        raise ValueError('DELIVERY_LIST_ORDER')
    walked = set()
    for parent, directories, files in os.walk(root, followlinks=False):
        for name in directories + files:
            path = Path(parent) / name
            info = path.lstat()
            if info.st_file_attributes & 0x400:
                raise ValueError('DELIVERY_REPARSE_POINT')
        for name in files:
            path = Path(parent) / name
            relative = path.relative_to(root).as_posix()
            if relative == 'seal.json':
                continue
            row = expected.get(relative)
            if row is None or not HEX.fullmatch(row['sha256']) or (
                str(path.stat().st_size) != row['bytes'] or file_sha(path) != row['sha256']
            ):
                raise ValueError(f'DELIVERY_CONTENT_MISMATCH {relative}')
            walked.add(relative)
    if walked != expected.keys():
        raise ValueError('DELIVERY_MISSING_FILE')
    return expected


def sealed(root, seal_sha, plan_sha, inventory_sha, execution_register_sha=None):
    seal_path = root / 'seal.json'
    if file_sha(seal_path) != seal_sha:
        raise ValueError('DELIVERY_SEAL_MISMATCH')
    seal = read_json(seal_path)
    mode = seal.get('executionMode')
    if plan_sha == PLAN and mode == SYNTHETIC_MODE:
        raise ValueError('FORMAL_SYNTHETIC_EVIDENCE_FORBIDDEN')
    if (seal['format'], seal['planSha256'], seal['inventorySha256']) != (
        'offline-coordinator-sealed-export-1', plan_sha, inventory_sha
    ):
        raise ValueError('DELIVERY_ANCHOR_MISMATCH')
    listed = checked_files(root, seal['files'])
    binding = read_json(root / 'host/binding.json')
    anchor = binding.get('anchor', {})
    if plan_sha == PLAN and (mode != 'FORMAL_NATIVE' or anchor.get('executionMode') != mode
                            or not HEX.fullmatch(anchor.get('approvalRawSha256', ''))
                            or execution_register_sha is None
                            or anchor.get('executionIdentityRegisterSha256') != execution_register_sha):
        raise ValueError('FORMAL_DELIVERY_AUTHORIZATION_BINDING_MISMATCH')
    if (plan_sha == SYNTHETIC_PLAN or mode == SYNTHETIC_MODE) and (
        plan_sha != SYNTHETIC_PLAN or mode != SYNTHETIC_MODE or anchor.get('executionMode') != mode
        or anchor.get('spec', {}).get('epoch') != '3900000778'
    ):
        raise ValueError('SYNTHETIC_DELIVERY_BINDING_MISMATCH')
    expected = []
    for row in binding['expected'].values():
        manifest = row['manifest']
        expected.append({**manifest, 'matchEvidenceId': row['matchEvidenceId'],
                         'toolAttemptBudget': ('50', '100', '180')[int(manifest['tierId'])]})
    runtime_fault = seal['runtimeFault']
    journals = [row for path, row in listed.items() if path.startswith('host/journal/')]
    jobs = [{'path': path, 'sha256': row['sha256'], 'sample': read_json(root / path)}
            for path, row in listed.items() if path.startswith('host/performance/')]
    return expected, journals, jobs, runtime_fault


def selected_telemetry(root, report, expected, inventory):
    available = {row['path']: row['sha256'] for row in inventory['files']}
    lookup = {(row['armId'], row['matchIndex']): row for row in expected}
    result = {}
    for match in report['matches']:
        arm, index, attempt = (match[field] for field in ('armId', 'matchIndex', 'acceptedAttempt'))
        root_sha = lookup[(arm, index)]['armRootSha256']
        name = f'offline-calibration/arms/{root_sha}/matches/2-{index}/attempt-{attempt}/trace.jsonl'
        trace = (root / name).read_bytes()
        sha = hashlib.sha256(trace).hexdigest()
        if available.get(name) != sha:
            raise ValueError(f'TELEMETRY_CONTENT_MISMATCH {name}')
        result[f'{arm}/{index}'] = dict(traceSha256=sha, **extract(trace, match['seatRows']))
    return result


def verify_delivery(binary, root, plan, inventory, wall_limit):
    log = io.StringIO()
    check_host('before-bounded-section7-verification')
    arguments = ['--verify-offline-directory', str(root / 'offline-calibration'), plan, inventory]
    os.environ['AGENTCAPITAL_VERIFIER_TIMINGS'] = '1'
    with tempfile.TemporaryDirectory(prefix='section7-verify-') as temporary:
        empty = Path(temporary) / 'empty-stdin'
        empty.touch()
        with contextlib.redirect_stdout(log):
            report, response = run(binary, empty, 'section7-delivery', arguments, wall_limit=wall_limit)
    measurement = json.loads(log.getvalue())
    print(log.getvalue().strip(), file=sys.stderr)
    request = canonical(dict(operation='verifyOfflineCalibration', argv=arguments, verifierSha256=file_sha(binary)))
    return report, response, request, measurement


def prepare(register, root, plan, inventory_sha, seal_sha, wall_limit, archive_expected=None, execution_register_sha=None):
    verifier_record = register['independentVerifiers']['bounded']['image']
    binary = pinned(verifier_record)
    component = register['reportAssembler']
    for record in component['sourceFiles']:
        pinned(record)
    for record in register['supportingVerifierTools']:
        pinned(record)
    pinned(register['metricsEvaluator']['artifact'])
    anchors = dict(planSha256=plan, inventorySha256=inventory_sha, verifierSha256=verifier_record['sha256'],
                   registerSha256=register['policyRegister']['sha256'], assemblerSha256=component['artifact']['sha256'],
                   analysisImplementationSha256=component['bootstrap']['sha256'])
    pinned(register['policyRegister'])
    if archive_expected is not None and plan == PLAN:
        raise ValueError('FORMAL_ARCHIVE_EVIDENCE_FORBIDDEN')
    if archive_expected is not None:
        expected, journals, jobs, fault = archive_expected, None, [], False
    else:
        expected, journals, jobs, fault = sealed(root, seal_sha, plan, inventory_sha, execution_register_sha)
    if plan == SYNTHETIC_PLAN:
        anchors['executionMode'] = SYNTHETIC_MODE
    if plan == PLAN:
        schedule = read_json(pinned(register['schedule']['manifest']))['matchesOrdered']
        fields = ('planSha256', 'armId', 'matchIndex', 'matchEvidenceId', 'matchSeed', 'scenarioSeed', 'armRootSha256', 'seats')
        if [[row[field] for field in fields] for row in expected] != [[row[field] for field in fields] for row in schedule]:
            raise ValueError('FORMAL_EXPECTED_INVENTORY_MISMATCH')
        expected = schedule
    report, response, request, sample = verify_delivery(binary, root, plan, inventory_sha, wall_limit)
    if fault:
        raise ValueError('FORMAL_RUNTIME_FAULT')
    if report['verdict'] not in ('OFFLINE_TRACE_VERIFIED', 'OFFLINE_INCOMPLETE'):
        raise ValueError(report['verdict'] + ' ' + ' '.join(report['failedChecks']))
    inventory = read_json(root / 'offline-calibration/evidence-inventory.json')
    if typed('OFFLINE_CAL_INVENTORY', inventory) != inventory_sha:
        raise ValueError('DELIVERY_INVENTORY_MISMATCH')
    provenance = dict(exitCode=str(sample['process_exit']), requestSha256=hashlib.sha256(request).hexdigest(),
                      responseSha256=hashlib.sha256(response).hexdigest())
    evidence_bytes = sum((root / row['path']).stat().st_size for row in inventory['files'])
    evidence_bytes += (root / 'offline-calibration/evidence-inventory.json').stat().st_size
    wall_ns = str(round(sample['wall_s'] * 10 ** 9))
    scope = 'SYNTHETIC_CAPACITY' if plan == SYNTHETIC_PLAN else 'BOUNDED_VERIFICATION_OF_ANCHORED_EVIDENCE'
    performance = dict(scope=scope, verifierWallNs=wall_ns,
                       evidenceBytes=str(evidence_bytes), warmupCount='0', repetitionCount='1',
                       verifierCommitCapBytes=str(sample['job_commit_cap_bytes']),
                       verifierPeakCommitBytes=str(sample['job_peak_process_commit_bytes']),
                       sampledVerifierWorkingSetLowerBoundBytes=str(sample['sampled_peak_working_set_lower_bound']),
                       verifierSamples=str(sample['samples']), windowsVersion=platform.version(),
                       processor=platform.processor(), nativeJobSamples=jobs)
    result = dict(report=report, expected=expected, anchors=anchors, verification=provenance, performance=performance,
                  telemetry=selected_telemetry(root, report, expected, inventory))
    if journals is not None:
        result.update(journals=journals)
    return result, response, request


def assemble(input_, entry):
    result = subprocess.run(['node', str(entry)], input=canonical(input_), capture_output=True, timeout=120)
    if result.returncode != 0:
        raise ValueError(result.stderr.decode('utf-8', errors='replace').strip())
    return result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('register', type=Path)
    parser.add_argument('delivery', type=Path)
    parser.add_argument('inventory_sha256')
    parser.add_argument('seal_sha256')
    parser.add_argument('--wall-seconds', type=int, default=2700)
    args = parser.parse_args()
    if not 0 < args.wall_seconds <= 2700 or any(
        not HEX.fullmatch(sha) for sha in (args.inventory_sha256, args.seal_sha256)
    ):
        raise ValueError('INVALID_EXTERNAL_ANCHORS_OR_WALL_LIMIT')
    register_bytes = args.register.read_bytes()
    register = json.loads(register_bytes)
    root = args.delivery.resolve(strict=True)
    prepared, _, _ = prepare(register, root, PLAN, args.inventory_sha256, args.seal_sha256, args.wall_seconds,
                              execution_register_sha=hashlib.sha256(register_bytes).hexdigest())
    sys.stdout.buffer.write(assemble(prepared, pinned(register['reportAssembler']['entry'])))


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError, KeyError, RuntimeError) as error:
        sys.exit(str(error))
