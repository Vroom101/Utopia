#!/bin/bash
# Orchestrator N1 verification: sequential, own processes only.
cd /c/Users/avane/Desktop/Utopia/contracts/uniswap-v4/market-settlement
E=/c/Users/avane/Desktop/Utopia/docs/integrations/uniswap/evidence/U2_N1_EVIDENCE
echo "pid $$ start $(date +%H:%M:%S)" > $E/orch_summary.txt
cargo test --offline --locked > $E/orch-full.log 2>&1; echo "full exit=$? $(grep -a 'test result' $E/orch-full.log | awk '{p+=$4;f+=$6} END{print "passed",p,"failed",f}')" >> $E/orch_summary.txt
for i in 1 2 3 4 5; do
  powershell -NoProfile -ExecutionPolicy Bypass -File ./verify-live.ps1 > $E/orch-gate-$i.log 2>&1; echo "gate-$i exit=$? $(grep -a 'EXECUTED_AND_PASSED=\|FAILED=' $E/orch-gate-$i.log | tr '\n' ' ')" >> $E/orch_summary.txt
done
for i in 1 2 3 4 5; do
  cargo test --offline --locked --test anvil_live live_recovery_reopens_every_interruption_boundary_without_resettling -- --nocapture > $E/orch-iso-$i.log 2>&1; echo "iso-$i exit=$? $(grep -a 'test result' $E/orch-iso-$i.log | head -1)" >> $E/orch_summary.txt
done
echo "DONE $(date +%H:%M:%S)" >> $E/orch_summary.txt
