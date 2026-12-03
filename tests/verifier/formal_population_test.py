"""Drive the original verifier CLI with a synthetic full-key void inventory and archived replay."""

from base64 import b64encode
import json
from pathlib import Path
import subprocess
import sys
import unittest

sys.dont_write_bytecode = True
from check_formal_preregistration import ARM, LOGS, PLAN, REPO, REVIEW, canonical, load, raw, typed


PREFIX = 'offline-calibration/'
PLAN_PATH = PREFIX + 'plan.json'
RULES_PATH = PREFIX + 'ruleset.json'
INVENTORY_PATH = PREFIX + 'evidence-inventory.json'
ARM_DIR = PREFIX + f'arms/{ARM}/'
LEDGER_PATH = ARM_DIR + 'attempt-ledger.json'
REVIEW_ONLY = {'matchEvidenceId', 'attemptOneManifestTypedSha256', 'attemptOneManifestRawSha256', 'toolAttemptBudget'}


def reviewed_matches():
    return load((REVIEW / 'FORMAL_DEV_SCHEDULE_MANIFEST.json').read_bytes())['matchesOrdered']


def refresh_inventory(files, plan):
    doc = dict(schemaRevision='offline-cal-2', planSha256=plan, files=[
        dict(path=path, sha256=raw(files[path])) for path in sorted(files) if path != INVENTORY_PATH
    ])
    files[INVENTORY_PATH] = canonical(doc)
    return typed('OFFLINE_CAL_INVENTORY', doc)


def synthetic_voids(counts, edit_manifest=None):
    files = {
        PLAN_PATH: (LOGS / 'formal-development-plan.canonical.json').read_bytes(),
        RULES_PATH: (REPO / 'fixtures/golden/retail/ruleset-0.9.p20.json').read_bytes(),
    }
    ledger = []
    for row in reviewed_matches():
        index = int(row['matchIndex'])
        count = counts.get(index, 0)
        if not count:
            continue
        records = []
        for attempt in range(1, count + 1):
            manifest = {field: value for field, value in row.items() if field not in REVIEW_ONLY}
            manifest['attempt'] = str(attempt)
            if edit_manifest is not None:
                edit_manifest(manifest)
            folder = ARM_DIR + f'matches/2-{index}/attempt-{attempt}/'
            header = dict(schemaVersion='0.9', type='TRACE_HEADER',
                          matchManifestSha256=typed('OFFLINE_CAL_MATCH_MANIFEST', manifest))
            end = dict(schemaVersion='0.9', type='TRACE_END', status='VOIDED', reason='HOST_CRASH')
            trace = b'\n'.join((canonical(header), canonical(end), b''))
            files[folder + 'offline-match-manifest.json'] = canonical(manifest)
            files[folder + 'trace.jsonl'] = trace
            records.append(dict(attempt=str(attempt), disposition='VOIDED', voidReason='HOST_CRASH',
                                manifestRawSha256=raw(canonical(manifest)), traceRawSha256=raw(trace),
                                agentInputsRawSha256=None, observationSidecarRawSha256=None,
                                byteCounterRawSha256=None, terminalRows=None))
        ledger.append(dict(matchIndex=str(index), matchEvidenceId=row['matchEvidenceId'], attempts=records, acceptedAttempt=None))
    files[LEDGER_PATH] = canonical(dict(schemaRevision='offline-cal-2', planSha256=PLAN, armId='ordinary', armRootSha256=ARM, rows=ledger))
    return files


def archived_retry():
    archive = REPO / 'fixtures/offline-calibration/retry-case'
    root = archive / 'bundle'
    files = {file.relative_to(root).as_posix(): file.read_bytes() for file in root.rglob('*') if file.is_file()}
    return files, (archive / 'plan-anchor.txt').read_text().strip()


def make_request(files, plan, delivery):
    return json.dumps(dict(schemaVersion='0.9', op='verifyOfflineCalibration', input=dict(
        planSha256=plan, inventorySha256=delivery, bundle={
            path: b64encode(data).decode('ascii') for path, data in files.items()
        })), separators=(',', ':')).encode('ascii')


class Reconciliation(unittest.TestCase):
    binary: Path

    def invoke(self, request):
        process = subprocess.run([str(self.binary)], input=request, capture_output=True, timeout=150, check=True)
        return load(process.stdout)

    def verify(self, files, plan=PLAN, delivery=None):
        delivery = delivery or refresh_inventory(files, plan)
        response = self.invoke(make_request(files, plan, delivery))
        self.assertTrue(response['ok'], response)
        return response['output']

    def failure(self, report, code):
        self.assertEqual(report['verdict'], 'OFFLINE_VERIFICATION_FAILED', report)
        self.assertFalse(report['coverageComplete'])
        self.assertEqual(report['failedChecks'], [code])
        self.assertEqual(report['matches'], [])

    def test_full_inventory_checks_all_432_synthetic_void_geneses(self):
        files = synthetic_voids(dict.fromkeys(range(432), 1))
        report = self.verify(files)
        self.assertEqual(report['planSha256'], PLAN)
        self.assertEqual(report['coverage'], 'FULL_MATRIX')
        self.assertEqual(report['verdict'], 'OFFLINE_INCOMPLETE')
        self.assertFalse(report['coverageComplete'])
        self.assertEqual(report['failedChecks'], [])
        self.assertEqual(report['matches'], [])
        self.assertEqual(report['missing'], [dict(armId='ordinary', matchIndex=str(index), reason='RETRIES_PENDING',
                                                attempts=[dict(attempt='1', disposition='VOIDED', voidReason='HOST_CRASH')])
                                             for index in range(432)])

    def test_missing_last_match_and_retry_exhaustion_are_distinct(self):
        counts = dict.fromkeys(range(431), 1)
        counts[430] = 3
        report = self.verify(synthetic_voids(counts))
        self.assertEqual(report['verdict'], 'OFFLINE_INCOMPLETE')
        self.assertFalse(report['coverageComplete'])
        self.assertEqual(len(report['missing']), 432)
        self.assertEqual(report['missing'][430]['reason'], 'RETRIES_EXHAUSTED')
        self.assertEqual([a['attempt'] for a in report['missing'][430]['attempts']], ['1', '2', '3'])
        self.assertEqual(report['missing'][431], dict(armId='ordinary', matchIndex='431', reason='NOT_EXECUTED'))

    def test_duplicate_match_ledger_row_and_duplicate_wire_file_fail_closed(self):
        files = synthetic_voids({0: 1})
        ledger = load(files[LEDGER_PATH])
        ledger['rows'].append(ledger['rows'][0])
        files[LEDGER_PATH] = canonical(ledger)
        self.failure(self.verify(files), 'OFFLINE_LEDGER_MISMATCH')
        request = make_request(files, PLAN, refresh_inventory(files, PLAN))
        entry = canonical(PLAN_PATH) + b':' + canonical(b64encode(files[PLAN_PATH]).decode('ascii'))
        response = self.invoke(request.replace(entry, entry + b',' + entry, 1))
        self.assertFalse(response['ok'])
        self.assertEqual(response['error']['code'], 'DUPLICATE_KEY')

    def test_rebased_extra_match_wrong_arm_wrong_stage_and_retry_gap_fail_closed(self):
        for old, new, expected in (
            ('/matches/2-0/', '/matches/2-432/', 'OFFLINE_COVERAGE_MISMATCH'),
            (ARM, 'ff' * 32, 'OFFLINE_ARM_ROOT_MISMATCH'),
            ('/matches/2-0/', '/matches/3-0/', 'OFFLINE_NAMESPACE_PATH'),
            ('/attempt-1/', '/attempt-2/', 'OFFLINE_ATTEMPT_ORDER'),
        ):
            with self.subTest(expected=expected):
                files = {path.replace(old, new): data for path, data in synthetic_voids({0: 1}).items()}
                self.failure(self.verify(files), expected)

    def test_rebased_wrong_rotation_seat_policy_and_last_genesis_fail_closed(self):
        mutations = (
            ('rotation', lambda doc: doc.update(rotation='1'), 'OFFLINE_MATCH_KEY_MISMATCH'),
            ('seat', lambda doc: doc['seats'][0].update(seatId='1'), 'OFFLINE_SEAT_ASSIGNMENT_MISMATCH'),
            ('policy', lambda doc: doc['seats'][0].update(policyIdentitySha256='ff' * 32), 'OFFLINE_POLICY_IDENTITY_MISMATCH'),
            ('genesis', lambda doc: doc.update(genesisStateSha256='ff' * 32), 'WRONG_GENESIS'),
        )
        for name, mutate, expected in mutations:
            with self.subTest(field=name):
                self.failure(self.verify(synthetic_voids({431: 1}, mutate)), expected)

    def test_corrupted_content_digest_against_unchanged_inventory(self):
        files = synthetic_voids({0: 1})
        delivery = refresh_inventory(files, PLAN)
        files[RULES_PATH] += b'\n'
        self.failure(self.verify(files, delivery=delivery), 'OFFLINE_INVENTORY_MISMATCH')

    def test_producer_completion_claim_cannot_replace_replay(self):
        files = synthetic_voids({0: 1})
        ledger = load(files[LEDGER_PATH])
        ledger['rows'][0]['acceptedAttempt'] = '1'
        ledger['rows'][0]['attempts'][0].update(disposition='COMPLETED', voidReason=None)
        files[LEDGER_PATH] = canonical(ledger)
        self.failure(self.verify(files), 'OFFLINE_LEDGER_MISMATCH')

    def test_full_inventory_replays_late_claimed_completion_before_admission(self):
        files = synthetic_voids(dict.fromkeys(range(432), 1))
        archived, _ = archived_retry()
        archived_attempt = {path.rsplit('/', 1)[-1]: data for path, data in archived.items()
                            if '/attempt-2/' in path}
        folder = ARM_DIR + 'matches/2-431/attempt-1/'
        trace_path = folder + 'trace.jsonl'
        trace = b'\n'.join((files[trace_path].splitlines()[0], archived_attempt['trace.jsonl'].splitlines()[-1], b''))
        files[trace_path] = trace
        ledger = load(files[LEDGER_PATH])
        selected = ledger['rows'][-1]
        selected['acceptedAttempt'] = '1'
        attempt = selected['attempts'][0]
        attempt.update(disposition='COMPLETED', voidReason=None, traceRawSha256=raw(trace),
                       terminalRows=[dict(seatId=str(seat), profitMgc='0', attemptsUsed='0') for seat in range(6)])
        for digest_field, name in (('agentInputsRawSha256', 'agent-inputs.json'),
                                   ('observationSidecarRawSha256', 'observation-sidecar.json'),
                                   ('byteCounterRawSha256', 'byte-counter-sidecar.json')):
            files[folder + name] = archived_attempt[name]
            attempt[digest_field] = raw(archived_attempt[name])
        files[LEDGER_PATH] = canonical(ledger)
        self.failure(self.verify(files), 'MISSING_TURN')

    def test_archived_retry_replays_before_selection_and_rejects_rebased_wrong_attempt(self):
        files, anchor = archived_retry()
        delivery = typed('OFFLINE_CAL_INVENTORY', load(files[INVENTORY_PATH]))
        report = self.verify(files, anchor, delivery)
        self.assertEqual(report['verdict'], 'OFFLINE_TRACE_VERIFIED', report)
        self.assertEqual(report['coverage'], 'PARTIAL_FIXTURE')
        self.assertEqual(len(report['matches']), 1)
        self.assertEqual(len(report['matches'][0]['seatRows']), 6)
        self.assertEqual(report['matches'][0]['acceptedAttempt'], '2')
        ledger_path = next(path for path in files if path.endswith('/attempt-ledger.json'))
        ledger = load(files[ledger_path])
        ledger['rows'][0]['acceptedAttempt'] = '1'
        files[ledger_path] = canonical(ledger)
        self.failure(self.verify(files, anchor), 'OFFLINE_LEDGER_MISMATCH')


if __name__ == '__main__':
    Reconciliation.binary = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(testRunner=unittest.TextTestRunner(stream=sys.stdout, verbosity=2))
