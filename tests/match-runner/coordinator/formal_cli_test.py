"""Test the formal CLI without starting any native image or creating authorization."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[4]
REPORT = ROOT / 'reports/formal_dev_readiness'
BASE = json.loads((REPORT / 'B3_CORRECTNESS_IDENTITIES.json').read_bytes())
SCHEDULE = json.loads((ROOT / 'reports/owner_review/FORMAL_DEV_SCHEDULE_MANIFEST.json').read_bytes())


def formal_spec():
    fields = ('systemRoot', 'image', 'ruleset', 'verifier', 'sourceArchive', 'buildInputs', 'cargoLock', 'configurations')
    return {**{field: BASE[field] for field in fields}, 'plan': SCHEDULE['plan'],
            'planSha256': SCHEDULE['planTypedSha256'], 'armRootSha256': SCHEDULE['armRootSha256'], 'epoch': '777001'}


class DryRun(unittest.TestCase):
    def run_cli(self, root, spec):
        file = root / 'inputs.json'
        file.write_text(json.dumps(spec), encoding='utf-8')
        result = subprocess.run([str(self.binary), 'formal', '--dry-run', str(file), str(root)],
                                capture_output=True, timeout=90)
        self.assertFalse((root / 'keys').exists(), 'dry-run allocated attempt storage')
        self.assertFalse((root / 'binding.json').exists(), 'dry-run allocated a run binding')
        return result

    def test_dry_run_matches_every_reviewed_key_without_dispatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            first = self.run_cli(Path(tmp), formal_spec())
            second = self.run_cli(Path(tmp), formal_spec())
        self.assertEqual(first.returncode, 0, first.stderr.decode())
        self.assertEqual(second.returncode, 0, second.stderr.decode())
        output, repeat = map(lambda process: json.loads(process.stdout), (first, second))
        self.assertEqual(output['nativeProcessSpawns'], 0)
        self.assertEqual(output['inventory'], repeat['inventory'])
        self.assertEqual(len(output['inventory']), 432)
        for ordinal, reviewed in enumerate(SCHEDULE['matchesOrdered']):
            actual = output['inventory'][f'ordinary-{ordinal:06}']
            self.assertEqual(actual['matchEvidenceId'], reviewed['matchEvidenceId'])
            self.assertEqual(actual['manifestRawSha256'], reviewed['attemptOneManifestRawSha256'])
            self.assertEqual(actual['manifestTypedSha256'], reviewed['attemptOneManifestTypedSha256'])
            for field in ('seats', 'matchSeed', 'scenarioSeed', 'priorityBaseSeat', 'tierId', 'rotation'):
                self.assertEqual(actual['manifest'][field], reviewed[field], field)

    def test_plan_arm_epoch_executable_configuration_fail_closed(self):
        cases = {
            'declared plan': lambda spec: spec.update(planSha256='0' * 64),
            'declared arm': lambda spec: spec.update(armRootSha256='0' * 64),
            'declared epoch': lambda spec: spec.update(epoch='777002'),
            'replacement epoch with recomputed anchor': self.replace_epoch,
            'executable hash': lambda spec: spec.update(image={**spec['image'], 'sha256': '0' * 64}),
            'configuration hash': lambda spec: spec['configurations'].update(idle={**spec['configurations']['idle'], 'sha256': '0' * 64}),
        }
        from copy import deepcopy
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for label, mutate in cases.items():
                with self.subTest(label=label):
                    spec = deepcopy(formal_spec())
                    mutate(spec)
                    result = self.run_cli(root, spec)
                    self.assertEqual(result.returncode, 1)
                    self.assertIn(b'COORDINATOR_BINDING', result.stderr)
                    self.assertEqual(result.stdout, b'')

    def test_real_formal_dispatch_refuses_synthetic_claim_before_worker_storage(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve(strict=True)
            register = REPORT / 'FINAL_EXECUTION_IDENTITY_REGISTER_rev3.json'
            real = formal_spec()
            real['executionIdentityRegisterPath'] = str(register)
            real_file = root / 'real-inputs.json'
            real_file.write_text(json.dumps(real), encoding='utf-8')
            synthetic = formal_spec()
            synthetic['executionIdentityRegisterPath'] = str(register)
            synthetic['epoch'] = '3900000778'
            synthetic['plan'] = {**synthetic['plan'], 'epoch': synthetic['epoch']}
            plan = hashlib.sha256(b'AGENTCAPITAL_OFFLINE_CAL_PLAN_V1\0' +
                                  json.dumps(synthetic['plan'], sort_keys=True, separators=(',', ':')).encode())
            arm = hashlib.sha256(b'AGENTCAPITAL_OFFLINE_CAL_ARM_V1\0' + plan.digest() + b'\0\x08ordinary')
            synthetic['planSha256'] = plan.hexdigest()
            synthetic['armRootSha256'] = arm.hexdigest()
            now = int(time.time())
            claim = root / 'synthetic-claim.json'
            claim.write_text(json.dumps(dict(
                decision='SYNTHETIC_FORMAL_TEST_ONLY', planSha256=plan.hexdigest(),
                armRootSha256=arm.hexdigest(), workers=2, runDirectory=str(root),
                specRawSha256=hashlib.sha256(json.dumps(synthetic).encode()).hexdigest(),
                coordinatorExecutableSha256=hashlib.sha256(self.binary.read_bytes()).hexdigest(),
                executionIdentityRegisterSha256=hashlib.sha256(register.read_bytes()).hexdigest(),
                notBeforeUnixSeconds=now - 60, dispatchDeadlineUnixSeconds=now + 600, expiresAtUnixSeconds=now + 900,
            )), encoding='utf-8')
            self.assertNotEqual(plan.hexdigest(), SCHEDULE['planTypedSha256'])
            result = subprocess.run([str(self.binary), 'formal', str(real_file), str(root),
                                     '--owner-authorization', str(claim)], capture_output=True, timeout=90)
            self.assertEqual(result.returncode, 1)
            self.assertIn(b'FORMAL_EXECUTION_NOT_AUTHORIZED', result.stderr)
            self.assertEqual(result.stdout, b'')
            self.assertEqual({entry.name for entry in root.iterdir()}, {real_file.name, claim.name})
            self.assertEqual(list(root.rglob('native-match-started.json')), [])

    @staticmethod
    def replace_epoch(spec):
        spec['plan']['epoch'] = '777002'
        canonical = json.dumps(spec['plan'], sort_keys=True, separators=(',', ':')).encode()
        spec['planSha256'] = hashlib.sha256(b'AGENTCAPITAL_OFFLINE_CAL_PLAN_V1\0' + canonical).hexdigest()


if __name__ == '__main__':
    DryRun.binary = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
