"""Measure bounded offline-cal-2 verification without launching native Agents."""

from argparse import ArgumentParser
from hashlib import sha256
import os
from pathlib import Path
from shutil import disk_usage
import sys
from tempfile import TemporaryDirectory
from time import perf_counter

sys.dont_write_bytecode = True
from verify_capacity import (GIB, MIB, WORKSPACE, available, emit, run, synthetic_voids,
                             load, INVENTORY_PATH, PLAN, typed)
from formal_population_test import ARM_DIR, LEDGER_PATH, canonical


def check_host(label):
    physical, commit = available()
    disk = disk_usage(WORKSPACE).free
    emit('preflight', label=label, available_physical=physical, available_commit=commit,
         free_disk=disk, required_physical=768 * MIB, required_commit=GIB, required_free_disk=20 * GIB)
    if physical < 768 * MIB or commit < GIB or disk < 20 * GIB:
        raise RuntimeError('requires 805306368 available physical bytes, 1073741824 available commit bytes '
                           'and 21474836480 free disk bytes')


def padded_population(root, per_trace):
    """Build 432 distinct bound voids one file at a time with JSON whitespace padding."""
    start = perf_counter()
    files = synthetic_voids(dict.fromkeys(range(432), 1))
    ledger = load(files.pop(LEDGER_PATH))
    hashes = {}
    raw_bytes = 0

    def write(path, prefix, data):
        nonlocal raw_bytes
        destination = root / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        digest = sha256(prefix)
        digest.update(data)
        with destination.open('wb') as stream:
            stream.write(prefix)
            stream.write(data)
        raw_bytes += len(prefix) + len(data)
        hashes[path] = digest.hexdigest()

    padding = b' ' * per_trace
    for path, bytes_ in files.items():
        write(path, padding[:per_trace - len(bytes_)] if path.endswith('/trace.jsonl') else b'', bytes_)
    for index, row in enumerate(ledger['rows']):
        trace = ARM_DIR + f'matches/2-{index}/attempt-1/trace.jsonl'
        row['attempts'][0]['traceRawSha256'] = hashes[trace]
    write(LEDGER_PATH, b'', canonical(ledger))
    inventory = dict(schemaRevision='offline-cal-2', planSha256=PLAN,
                     files=[dict(path=path, sha256=digest) for path, digest in sorted(hashes.items())])
    write(INVENTORY_PATH, b'', canonical(inventory))
    emit('construct', label='432-padded-voids', workload='byte_volume_and_void_genesis_only',
         raw_bytes=raw_bytes, files=len(hashes), wall_s=perf_counter() - start,
         request_json_parse_s=0, base64_decode_s=0, byte_volume_per_trace=per_trace)
    return typed('OFFLINE_CAL_INVENTORY', inventory)


def archived_replay(binary, empty_request):
    for mode in ('serial', 'parallel'):
        archive = WORKSPACE / 'logs/phaseB' / mode
        root = archive / 'qualification-export/offline-calibration'
        start = perf_counter()
        inventory = load((root / 'evidence-inventory.json').read_bytes())
        delivery = typed('OFFLINE_CAL_INVENTORY', inventory)
        files = sorted(p for p in root.rglob('*') if p.is_file())
        emit('construct', label=f'phase-b-{mode}', workload='retained_native_semantic_replay',
             raw_bytes=sum(p.stat().st_size for p in files), files=len(files), wall_s=perf_counter() - start,
             request_json_parse_s=0, base64_decode_s=0)
        report, _ = run(binary, empty_request, f'phase-b-{mode}',
                        ['--verify-offline-directory', str(root), inventory['planSha256'], delivery])
        if (report['verdict'] != 'OFFLINE_TRACE_VERIFIED' or len(report['matches']) != 3
                or report['inventorySha256'] != delivery):
            raise RuntimeError(f'{mode} archived verdict or inventory mismatch')
        expected = {}
        for response_path in archive.glob('keys/*/1/worker/replay-*/response.json'):
            verified = load(response_path.read_bytes())['output']['matches']
            if len(verified) != 1:
                raise RuntimeError(f'invalid retained replay response {response_path}')
            expected[verified[0]['matchIndex']] = verified[0]
        if report['matches'] != sorted(expected.values(), key=lambda row: int(row['matchIndex'])):
            raise RuntimeError(f'{mode} archived Match or Seat row mismatch')
        emit('semantic_parity', mode=mode, matches=3, seat_rows=18)


def main(binary):
    check_host('start')
    os.environ['AGENTCAPITAL_VERIFIER_TIMINGS'] = '1'
    with TemporaryDirectory(prefix='bounded-capacity-', dir=WORKSPACE / 'logs/phaseD') as temporary:
        root = Path(temporary)
        empty_request = root / 'empty-stdin'
        empty_request.touch()
        archived_replay(binary, empty_request)
        check_host('before_432_file_construction')
        delivery = padded_population(root, 2_500_000)
        check_host('before_432_verifier')
        report, _ = run(binary, empty_request, '432-padded-voids',
                        ['--verify-offline-directory', str(root / 'offline-calibration'), PLAN, delivery],
                        wall_limit=300)
        if (report['verdict'] != 'OFFLINE_INCOMPLETE' or report['matches']
                or report['inventorySha256'] != delivery or len(report['missing']) != 432
                or any(row['matchIndex'] != str(index) or row['reason'] != 'RETRIES_PENDING'
                       for index, row in enumerate(report['missing']))):
            raise RuntimeError('full-volume void inventory or order mismatch')
        emit('reconciliation', planned=432, replayed_void_geneses=432, admitted_matches=0, admitted_seat_rows=0)


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    main(parser.parse_args().binary.resolve(strict=True))
