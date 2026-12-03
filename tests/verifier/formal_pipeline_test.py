"""Qualification tests for the real and synthetic sealed-delivery admission boundary."""

import json
from pathlib import Path
import tempfile
import unittest

import run_development_report as pipeline


class FormalAdmission(unittest.TestCase):
    def test_real_plan_admission_refuses_synthetic_execution_mode(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            binding = root / 'host/binding.json'
            binding.parent.mkdir()
            binding.write_bytes(b'{"expected":{}}')
            inventory_sha = 'a' * 64
            document = dict(
                format='offline-coordinator-sealed-export-1', planSha256=pipeline.PLAN,
                inventorySha256=inventory_sha, coverageComplete=True, runtimeFault=False,
                executionMode='SYNTHETIC_FORMAL_TEST_ONLY',
                files=[dict(path='host/binding.json', sha256=pipeline.file_sha(binding),
                            bytes=str(binding.stat().st_size))],
            )
            seal = root / 'seal.json'
            seal.write_text(json.dumps(document), encoding='utf-8')
            with self.assertRaisesRegex(ValueError, 'FORMAL_SYNTHETIC_EVIDENCE_FORBIDDEN'):
                pipeline.sealed(root, pipeline.file_sha(seal), pipeline.PLAN, inventory_sha)



def run_measured_coordinator(binary, root):
    """Run the Rust formal-entry test under a Job and retain the process evidence."""
    import ctypes as ctypes
    import os
    import subprocess
    from time import perf_counter, sleep

    from verify_capacity import (Counters, JobLimits, assign_job, check_windows, close_handle,
                                 create_job, memory_info, query_job, resume_process, set_job)

    case = 'synthetic_schedule_resumes_all_432_without_duplicates_or_export_drift'
    arguments = [str(binary), case, '--nocapture', '--test-threads=1']
    job = create_job(None, None)
    check_windows(job)
    limits = JobLimits()
    limits.basic.flags = 0x200 | 0x2000  # Job commit cap and kill on close.
    limits.job_memory = 4 << 30
    peak = samples = 0
    started = perf_counter()
    log = root / 'synthetic-coordinator.log'
    try:
        check_windows(set_job(job, 9, ctypes.byref(limits), ctypes.sizeof(limits)))
        with log.open('wb') as output, subprocess.Popen(
            arguments, stdout=output, stderr=subprocess.STDOUT, creationflags=0x4,
            env={**os.environ, 'PHASE_F_TEST_ROOT': str(root / 'workloads')},
        ) as process:
            try:
                handle = int(process._handle)
                check_windows(assign_job(job, handle))
                if resume_process(handle) != 0:
                    raise RuntimeError('Unable to resume formal test in its Job')
                while process.poll() is None:
                    record = Counters(length=ctypes.sizeof(Counters))
                    if memory_info(handle, ctypes.byref(record), record.length):
                        peak = max(peak, record.working_set)
                        samples += 1
                    if perf_counter() - started > 1800:
                        raise TimeoutError('Synthetic formal test exceeded its wall limit')
                    sleep(0.05)
                check_windows(query_job(job, 9, ctypes.byref(limits), ctypes.sizeof(limits), None))
            finally:
                if process.poll() is None:
                    process.kill()
    finally:
        close_handle(job)
    measurement = dict(arguments=arguments, exitCode=process.returncode, wallSeconds=perf_counter() - started,
                       sampledCoordinatorWorkingSetLowerBoundBytes=peak, samples=samples,
                       peakJobCommitBytes=limits.peak_job_memory, jobCommitCapBytes=limits.job_memory)
    (root / 'synthetic-coordinator-measurement.json').write_text(
        json.dumps(measurement, sort_keys=True, indent=2) + '\n', encoding='utf-8')
    if process.returncode:
        raise RuntimeError(f'Synthetic formal test exited {process.returncode}. See {log}')
    for line in log.read_text(encoding='utf-8').splitlines():
        if 'SYNTHETIC_FULL_ROOT=' in line:
            return Path(line.split('SYNTHETIC_FULL_ROOT=', 1)[1].split(' INDEPENDENT_WORKER_LIMIT=', 1)[0])
    raise ValueError('Missing complete synthetic run root')


def anchors_for(delivery):
    file = delivery / 'seal.json'
    seal = pipeline.read_json(file)
    return seal['planSha256'], seal['inventorySha256'], pipeline.file_sha(file)


def disk_bytes(root):
    return sum(path.stat().st_size for path in root.rglob('*') if path.is_file())


def check_complete(register_path, register, run, log):
    import subprocess
    import sys
    from time import perf_counter

    def invoke(delivery):
        prepared, response, request = pipeline.prepare(register, delivery, plan, external_inventory, seal_sha, 900)
        assert prepared['anchors']['verifierSha256'] == '580a9169967b1d57c7f998ad60a0e931f7abcf9050cb10fae125107dd9500980'
        return prepared, response, request

    delivery = run / 'sealed-export'
    resumed = run.with_suffix('.resumed') / 'sealed-export'
    assert anchors_for(delivery) == anchors_for(resumed)
    assert (delivery / 'seal.json').read_bytes() == (resumed / 'seal.json').read_bytes()
    plan, inventory_sha, seal_sha = anchors_for(delivery)
    captured = [json.loads(line.rsplit(' INVENTORY=', 1)[1])
                for line in (log / 'synthetic-coordinator.log').read_text(encoding='utf-8').splitlines()
                if 'SYNTHETIC_FULL_ROOT=' in line]
    assert captured == [inventory_sha]
    external_inventory, = captured
    real_admission = subprocess.run(
        [sys.executable, '-B', str(pipeline.HERE / 'run_development_report.py'), str(register_path),
         str(delivery), external_inventory, seal_sha], capture_output=True, timeout=90,
    )
    assert real_admission.returncode == 1 and not real_admission.stdout
    assert real_admission.stderr.strip() == b'FORMAL_SYNTHETIC_EVIDENCE_FORBIDDEN', real_admission.stderr
    start = perf_counter()
    first, response, request = invoke(delivery)
    repeat, response_again, request_again = invoke(delivery)
    assert response == response_again and request == request_again
    assert first['anchors'] == repeat['anchors'] and first['verification'] == repeat['verification']
    # The report includes measured performance, which varies between invocations.
    # Use the first real sample as the same immutable report input for both verified responses.
    repeat_performance = repeat['performance']
    repeat['performance'] = first['performance']
    assert first == repeat
    entry = pipeline.pinned(register['reportAssembler']['entry'])
    report_bytes = pipeline.assemble(first, entry)
    assert pipeline.assemble(repeat, entry) == report_bytes
    report = json.loads(report_bytes)
    sections = report['sections']
    assert report['executionMode'] == pipeline.SYNTHETIC_MODE
    assert report['execution'] == 'EXECUTION_NOT_VERIFIED'
    assert [section['number'] for section in sections] == list(map(str, range(1, 16)))
    assert sections[11]['data']['coverageComplete'] is True
    assert sections[11]['data']['verifiedMatches'] == '432'
    assert sections[11]['data']['verifiedSeats'] == '2592'
    assert sections[12]['data']['verdict'] == 'OFFLINE_TRACE_VERIFIED'
    assert len(sections[0]['data']['seats']) == 2592
    assert len(sections[10]['data']['bootstrapDraws']) == 2000
    assert len(report['retailProposals']) == 8
    assert all(row['status'] == 'PROPOSED_POLICY' for row in report['retailProposals'])
    missing = {row['field']: row for section in sections for row in section['unavailable']}
    for field in ('channelCogsMgc', 'unpaidChargesMgc', 'resourceSalvageMgc', 'firstValidResponse'):
        assert missing[field]['status'] == 'UNAVAILABLE' and missing[field]['value'] is None
    (log / 'synthetic-report.json').write_bytes(report_bytes)
    (log / 'synthetic-verifier-response.json').write_bytes(response)
    print(json.dumps(dict(stage='syntheticComplete', anchors=anchors_for(delivery), matches=432, seatRows=2592,
                          reportSha256=pipeline.file_sha(log / 'synthetic-report.json'),
                          reportBytes=len(report_bytes), sealedDiskBytes=disk_bytes(delivery),
                          uninterruptedRunDiskBytes=disk_bytes(run), resumedRunDiskBytes=disk_bytes(run.with_suffix('.resumed')),
                          verifierFirst=first['performance'], verifierRepeat=repeat_performance,
                          verificationAndAssemblyWallSeconds=perf_counter() - start)), flush=True)


def check_incomplete(register, delivery):
    prepared, _, _ = pipeline.prepare(register, delivery, *anchors_for(delivery), 300)
    output = json.loads(pipeline.assemble(prepared, pipeline.pinned(register['reportAssembler']['entry'])))
    sections = output['sections']
    assert sections[11]['data']['coverageComplete'] is False
    assert 0 < int(sections[11]['data']['verifiedMatches']) < 432
    assert sections[12]['data']['verdict'] == 'OFFLINE_INCOMPLETE'
    assert all(sections[index]['status'] == 'UNAVAILABLE' and sections[index]['data'] is None
               for index in (0, 1, 2, 3, 10))
    print(json.dumps(dict(stage='lateReplayFailure', verifiedMatches=sections[11]['data']['verifiedMatches'],
                          verdict=sections[12]['data']['verdict'])), flush=True)


def check_retained_archive(register, delivery):
    prepared, _, _ = pipeline.prepare(register, delivery, *anchors_for(delivery), 300)
    output = json.loads(pipeline.assemble(prepared, pipeline.pinned(register['reportAssembler']['entry'])))
    sections = output['sections']
    assert len(sections) == 15 and sections[11]['data']['coverageComplete'] is True
    assert sections[11]['data']['verifiedMatches'] == '3' and sections[11]['data']['verifiedSeats'] == '18'
    assert sections[12]['data']['verdict'] == 'OFFLINE_TRACE_VERIFIED'
    assert sections[0]['status'] == 'UNAVAILABLE'
    print(json.dumps(dict(stage='retainedArchiveDouble', verifiedMatches=3, verifiedSeats=18,
                          capture=prepared['performance'])), flush=True)


def connected(args):
    from time import perf_counter

    register = pipeline.read_json(args.register)
    start = perf_counter()
    run = args.completed_run or run_measured_coordinator(args.test_binary, args.log)
    check_complete(args.register, register, run, args.log)
    check_incomplete(register, args.incomplete)
    check_retained_archive(register, args.retained)
    print(json.dumps(dict(stage='connectedTotal', wallSeconds=perf_counter() - start)), flush=True)


if __name__ == '__main__':
    import argparse
    import sys

    if len(sys.argv) > 1 and sys.argv[1] == 'connected':
        parser = argparse.ArgumentParser()
        runner = parser.add_mutually_exclusive_group(required=True)
        runner.add_argument('--test-binary', type=Path)
        runner.add_argument('--completed-run', type=Path)
        for argument in ('register', 'log', 'incomplete', 'retained'):
            parser.add_argument('--' + argument, type=Path, required=True)
        connected(parser.parse_args(sys.argv[2:]))
    else:
        unittest.main(verbosity=2)


