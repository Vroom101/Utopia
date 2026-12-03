"""Measure original offline-cal-2 verifier ingress and archived replay on Windows."""

from argparse import ArgumentParser
from base64 import b64encode
import ctypes as c
from ctypes import wintypes as w
from hashlib import sha256
import json
from pathlib import Path
from shutil import disk_usage
import subprocess
import sys
import tempfile
from time import perf_counter, sleep

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'verifier'))
from formal_population_test import (ARM, INVENTORY_PATH, LOGS, PLAN, PLAN_PATH, REPO, RULES_PATH,
                                    load, refresh_inventory, synthetic_voids, typed)


GIB = 1 << 30
MIB = 1 << 20
WORKSPACE = REPO.parent
PILOT = WORKSPACE / 'logs/regression/W6-pilot-output/serial'
WINDOWS = c.WinDLL('kernel32', use_last_error=True)
PSAPI = c.WinDLL('psapi', use_last_error=True)


class Memory(c.Structure):
    _fields_ = [('length', w.DWORD), ('load', w.DWORD)] + [(name, c.c_ulonglong) for name in (
        'total_physical', 'free_physical', 'commit_limit_for_process', 'free_commit_for_process',
        'total_virtual', 'free_virtual', 'free_extended_virtual')]


class Counters(c.Structure):
    _fields_ = [('length', w.DWORD), ('faults', w.DWORD)] + [(name, c.c_size_t) for name in (
        'peak_working_set', 'working_set', 'peak_paged_pool', 'paged_pool', 'peak_nonpaged_pool',
        'nonpaged_pool', 'pagefile_usage', 'peak_pagefile_usage', 'private_usage')]


class BasicJobLimits(c.Structure):
    _fields_ = [('process_time', c.c_longlong), ('job_time', c.c_longlong), ('flags', w.DWORD),
                ('min_working_set', c.c_size_t), ('max_working_set', c.c_size_t),
                ('active_processes', w.DWORD), ('affinity', c.c_size_t),
                ('priority', w.DWORD), ('scheduling', w.DWORD)]


class JobLimits(c.Structure):
    _fields_ = [('basic', BasicJobLimits), ('io', c.c_ulonglong * 6), ('process_memory', c.c_size_t),
                ('job_memory', c.c_size_t), ('peak_process_memory', c.c_size_t), ('peak_job_memory', c.c_size_t)]


def bind(dll, name, result, *params):
    function = getattr(dll, name)
    function.restype = result
    function.argtypes = params
    return function


memory_status = bind(WINDOWS, 'GlobalMemoryStatusEx', w.BOOL, c.POINTER(Memory))
memory_info = bind(PSAPI, 'GetProcessMemoryInfo', w.BOOL, w.HANDLE, c.POINTER(Counters), w.DWORD)
resume_process = bind(c.WinDLL('ntdll'), 'NtResumeProcess', c.c_long, w.HANDLE)
create_job = bind(WINDOWS, 'CreateJobObjectW', w.HANDLE, c.c_void_p, w.LPCWSTR)
set_job = bind(WINDOWS, 'SetInformationJobObject', w.BOOL, w.HANDLE, c.c_int, c.c_void_p, w.DWORD)
assign_job = bind(WINDOWS, 'AssignProcessToJobObject', w.BOOL, w.HANDLE, w.HANDLE)
query_job = bind(WINDOWS, 'QueryInformationJobObject', w.BOOL, w.HANDLE, c.c_int, c.c_void_p, w.DWORD, c.c_void_p)
close_handle = bind(WINDOWS, 'CloseHandle', w.BOOL, w.HANDLE)


def check_windows(result):
    if not result:
        raise c.WinError(c.get_last_error())


def available():
    record = Memory(length=c.sizeof(Memory))
    check_windows(memory_status(c.byref(record)))
    return record.free_physical, record.free_commit_for_process


def emit(stage, **values):
    print(json.dumps(dict(stage=stage, **values), sort_keys=True), flush=True)


def archive(root):
    return {p.relative_to(root).as_posix(): p.read_bytes() for p in sorted(root.rglob('*')) if p.is_file()}


def build(output, files, plan, digest=None):
    """Write the exact JSON request shape one file at a time with bounded client memory."""
    start = perf_counter()
    raw_bytes = 0
    count = 0
    with output.open('wb') as stream:
        stream.write(b'{"schemaVersion":"0.9","op":"verifyOfflineCalibration","input":{"planSha256":')
        stream.write(json.dumps(plan).encode('ascii'))
        if digest is not None:
            stream.write(b',"inventorySha256":' + json.dumps(digest).encode('ascii'))
        stream.write(b',"bundle":{')
        for key, value in files:
            if count:
                stream.write(b',')
            stream.write(json.dumps(key).encode('ascii') + b':"')
            stream.write(b64encode(value))
            stream.write(b'"')
            raw_bytes += len(value)
            count += 1
        stream.write(b'}}}')
    return dict(build_s=perf_counter() - start, raw_bytes=raw_bytes, request_bytes=output.stat().st_size, files=count)


def run(binary, request, label, arguments=(), *, wall_limit=150):
    start = perf_counter()
    job = create_job(None, None)
    check_windows(job)
    limits = JobLimits()
    # Windows JobObjectExtendedLimitInformation: commit limit and kill on close.
    limits.basic.flags = 0x100 | 0x2000
    limits.process_memory = 8 * GIB
    peak_working, peak_private, samples = 0, 0, 0
    min_available, min_commit = available()
    stop = None
    try:
        check_windows(set_job(job, 9, c.byref(limits), c.sizeof(limits)))
        with (request.open('rb') as source, tempfile.TemporaryFile(dir=request.parent) as stderr,
              tempfile.TemporaryFile(dir=request.parent) as stdout):
            # Suspend until the commit cap is installed, including on entry points
            # that immediately start reading evidence without waiting for stdin.
            with subprocess.Popen([str(binary), *arguments], stdin=source, stdout=stdout, stderr=stderr,
                                  creationflags=0x00000004) as process:
                try:
                    handle = int(process._handle)  # Windows Popen process HANDLE, owned by Popen.
                    check_windows(assign_job(job, handle))
                    nt_status = resume_process(handle)
                    if nt_status != 0:
                        raise RuntimeError(f'NtResumeProcess failed with NTSTATUS {nt_status:#x}')
                    while process.poll() is None:
                        record = Counters(length=c.sizeof(Counters))
                        if memory_info(handle, c.byref(record), record.length):
                            peak_working = max(peak_working, record.working_set)
                            peak_private = max(peak_private, record.private_usage)
                            samples += 1
                        physical, commit = available()
                        min_available, min_commit = min(min_available, physical), min(min_commit, commit)
                        if physical < 512 * MIB or commit < GIB or perf_counter() - start > wall_limit:
                            stop = f'host pressure or {wall_limit} s wall limit'
                            process.kill()
                            break
                        sleep(0.025)
                    status = process.wait(timeout=5)
                finally:
                    if process.poll() is None:
                        process.kill()
            stdout.seek(0)
            stderr.seek(0)
            trace = stderr.read().decode('utf-8', errors='replace')
            result = stdout.read()
        check_windows(query_job(job, 9, c.byref(limits), c.sizeof(limits), None))
    finally:
        close_handle(job)
    phases = {}
    for line in trace.splitlines():
        if line.startswith('PHASEC '):
            _, name, ns = line.split()
            phases[name] = int(ns) / 1e9
    emit('verifier', label=label, binary=binary.name, process_exit=status, wall_s=perf_counter() - start,
         sampled_peak_working_set_lower_bound=peak_working, sampled_peak_private_lower_bound=peak_private,
         job_peak_process_commit_bytes=limits.peak_process_memory, job_commit_cap_bytes=limits.process_memory,
         samples=samples, min_available_physical=min_available, min_available_commit=min_commit,
         phases_s=phases, stop=stop, stdout_sha256=sha256(result).hexdigest(),
         stderr_non_timing=[line for line in trace.splitlines() if not line.startswith('PHASEC ')])
    if status != 0 or stop:
        raise RuntimeError(f'verifier workload {label} exited {status}, stop={stop}')
    response = load(result)
    if not response['ok']:
        raise RuntimeError(response)
    return response['output'], result


def stress_files(template, copies, synthetic):
    # A deliberately wrong arm root reaches the same read/JSON/base64 path and
    # prevents repeating archived bytes from being used as semantic replay.
    yield PLAN_PATH, (LOGS / 'formal-development-plan.canonical.json').read_bytes()
    yield RULES_PATH, template[RULES_PATH]
    members = {key.rsplit('/', 1)[-1]: value for key, value in template.items() if '/attempt-1/' in key}
    if len(members) != 5:
        raise ValueError('one five-file archived completion is required')
    if synthetic:
        members = {key: bytes(len(value)) for key, value in members.items()}
    wrong_root = 'ff' * 32
    assert wrong_root != ARM
    for index in range(copies):
        for name, value in members.items():
            yield f'offline-calibration/arms/{wrong_root}/matches/2-{index}/attempt-1/{name}', value


def main(args):
    log_dir = WORKSPACE / 'logs/phaseC'
    physical, commit = available()
    free_disk = disk_usage(log_dir).free
    emit('preflight', available_physical=physical, available_commit=commit, free_disk=free_disk,
         contention='Concurrent match execution and other host processes may compete for CPU, memory and I/O.')
    if free_disk < 20 * GIB or min(physical, commit) < GIB:
        raise RuntimeError('needs at least 20 GiB free disk and 1 GiB available physical/commit for bounded tests')
    with tempfile.TemporaryDirectory(prefix='capacity-request-', dir=log_dir) as temporary:
        request = Path(temporary) / 'request.json'
        template, biggest = None, 0
        for case in sorted(PILOT.iterdir()):
            files = archive(case / 'bundle')
            payload = sum(len(value) for value in files.values())
            members = sum(len(value) for key, value in files.items() if '/attempt-1/' in key)
            emit('archived_size', label=case.name, raw_bundle_bytes=payload, attempt_bytes=members,
                 base64_bundle_bytes=sum(4 * ((len(data) + 2) // 3) for data in files.values()))
            if members > biggest:
                template, biggest = files, members
        if template is None:
            raise ValueError('missing W6 archive')
        for name in ('ordinary-0', 'ordinary-1', 'ordinary-2'):
            case = PILOT / name
            files = archive(case / 'bundle')
            anchor = load(files[INVENTORY_PATH])['planSha256']
            delivery = typed('OFFLINE_CAL_INVENTORY', load(files[INVENTORY_PATH]))
            # Match trusted archived W6 identifiers before replaying.
            retained = load((case / 'verification-report.json').read_bytes())['output']
            if retained['planSha256'] != anchor or retained['inventorySha256'] != delivery:
                raise ValueError(f'{name} archive disagrees with its retained verifier report')
            emit('construct', label=name, workload='archived_semantic_replay',
                 **build(request, files.items(), anchor, delivery))
            report, original = run(args.verifier, request, name)
            _, profiled = run(args.probe, request, name)
            if original != profiled or report != retained or len(report['matches']) != 1 or not report['coverageComplete']:
                raise ValueError(f'{name} semantic/diagnostic parity failure')
        label = '432-void-inventory'
        files = synthetic_voids(dict.fromkeys(range(432), 1))
        emit('construct', label=label, workload='synthetic_population',
             **build(request, files.items(), PLAN, refresh_inventory(files, PLAN)))
        report, original = run(args.verifier, request, label)
        _, profiled = run(args.probe, request, label)
        if original != profiled or report['verdict'] != 'OFFLINE_INCOMPLETE' or len(report['missing']) != 432:
            raise ValueError('synthetic population parity failure')
        for copies, synthetic in [(36, True), *[(n, False) for n in args.copies]]:
            label = ('synthetic-bytes-' if synthetic else 'archived-bytes-') + str(copies)
            stats = build(request, stress_files(template, copies, synthetic), PLAN)
            emit('construct', label=label, workload='byte_volume_only', **stats)
            physical, commit = available()
            # Incoming UTF-8 Vec, parsed base64 strings, decoded Vecs and transient
            # allocations. Leave at least 512 MiB spare physical memory for the host.
            ingress_floor = 2 * stats['request_bytes'] + stats['raw_bytes']
            reserve = ingress_floor + 640 * MIB
            if min(physical, commit) < reserve:
                emit('size_skipped', label=label, ingress_floor_bytes=ingress_floor, launch_reserve_bytes=reserve,
                     available_physical=physical, available_commit=commit)
                continue
            report, original = run(args.verifier, request, label)
            _, profiled = run(args.probe, request, label)
            if original != profiled or report['failedChecks'] != ['OFFLINE_ARM_ROOT_MISMATCH']:
                raise ValueError(f'{label} must fail at namespace after complete decode')


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('verifier', type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument('probe', type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument('--copies', type=int, nargs='+', default=[36, 108, 144, 432], choices=range(1, 433))
    main(parser.parse_args())
