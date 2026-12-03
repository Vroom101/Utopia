#!/bin/sh
# Verifies the frozen B0 contract artifacts. Run from the repository root: sh <path>/verify_b0_freeze.sh
# Exit 0 only if every frozen file matches, V6 reference is intact and the Ruleset digests match.
HASHES="$(dirname "$0")/B0_FREEZE_HASHES.txt"
fail=0
sha256sum -c "$HASHES" --quiet || fail=1
[ "$(sha256sum fixtures/golden/retail/ruleset-0.9.p20.json | cut -d' ' -f1)" = "fa90eecc6163523fdfed81d976f4d10e27c31a83284938f3d17907ab8c0bf772" ] || { echo "RAW RULESET DIGEST MISMATCH"; fail=1; }
grep -q '"rulesetSha256": "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb"' fixtures/golden/retail/scenario-rng.json || { echo "TYPED RULESET DIGEST NOT FOUND"; fail=1; }
while read h p; do p=${p#\*}; [ "$(sha256sum "schemas/$p" | cut -d' ' -f1)" = "$h" ] || { echo "SCHEMA LOCK MISMATCH $p"; fail=1; }; done < interfaces/SCHEMA_RETAIL_0_9.sha256
[ $fail = 0 ] && echo "B0_FREEZE_INTACT" || echo "B0_FREEZE_BROKEN"
exit $fail
