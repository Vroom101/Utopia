"""Exercise the directory entry point with the same reconciliation cases as wire ingress."""

from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

sys.dont_write_bytecode = True
import formal_population_test as wire


class BoundedReconciliation(wire.Reconciliation):
    def invoke_directory(self, files, plan, delivery, command=None):
        delivery = delivery or wire.refresh_inventory(files, plan)
        with TemporaryDirectory(prefix='bounded-population-') as temporary:
            root = Path(temporary)
            # Write in reverse order so report order comes from the verifier.
            for name in reversed(sorted(files)):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(files[name])
            process = subprocess.run(
                (command + [str(root / 'offline-calibration'), delivery] if command else
                 [str(self.binary), '--verify-offline-directory', str(root / 'offline-calibration'), plan, delivery]),
                capture_output=True, timeout=150,
            )
        return process

    def verify(self, files, plan=wire.PLAN, delivery=None):
        process = self.invoke_directory(files, plan, delivery)
        process.check_returncode()
        response = wire.load(process.stdout)
        self.assertTrue(response['ok'], response)
        return response['output']

    def test_duplicate_match_ledger_row_and_duplicate_wire_file_fail_closed(self):
        # A directory has unique filenames. Duplicate JSON transport keys have
        # their own test in the original wire suite.
        files = wire.synthetic_voids({0: 1})
        ledger = wire.load(files[wire.LEDGER_PATH])
        ledger['rows'].append(ledger['rows'][0])
        files[wire.LEDGER_PATH] = wire.canonical(ledger)
        self.failure(self.verify(files), 'OFFLINE_LEDGER_MISMATCH')

    def test_archived_report_matches_wire_byte_for_byte(self):
        files, plan = wire.archived_retry()
        delivery = wire.typed('OFFLINE_CAL_INVENTORY', wire.load(files[wire.INVENTORY_PATH]))
        bounded = self.invoke_directory(files, plan, delivery)
        original = subprocess.run(
            [str(self.binary)], input=wire.make_request(files, plan, delivery), capture_output=True, timeout=150, check=True,
        )
        bounded.check_returncode()
        self.assertTrue(wire.load(bounded.stdout)['ok'])
        self.assertEqual(bounded.stdout, original.stdout)

    def test_metrics_handoff_refuses_missing_formal_completions(self):
        command = ['node', str(Path(__file__).with_name('run-bounded-development.mjs')),
                   str(self.binary), wire.raw(self.binary.read_bytes())]
        process = self.invoke_directory(wire.synthetic_voids({0: 1}), wire.PLAN, None, command)
        self.assertEqual(process.returncode, 1, process.stdout)
        self.assertEqual(process.stderr.strip(), b'OFFLINE_INCOMPLETE')
        self.assertEqual(process.stdout, b'')

    def test_per_file_limit_refuses_oversized_evidence(self):
        files = wire.synthetic_voids({0: 1})
        delivery = wire.refresh_inventory(files, wire.PLAN)
        trace = next(path for path in files if path.endswith('/trace.jsonl'))
        files[trace] = b' ' * ((8 << 20) + 1)
        self.failure(self.verify(files, delivery=delivery), 'OFFLINE_FILE_SIZE_LIMIT')


if __name__ == '__main__':
    BoundedReconciliation.binary = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(testRunner=unittest.TextTestRunner(stream=sys.stdout, verbosity=2))
