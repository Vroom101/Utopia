"""AgentCapital deployment tools. Execute with Python 3.10 or newer."""
import argparse
import json
import sys

from config import ENV, Invalid, load_config, matches, read_json, require
from evidence import KINDS, package
from gas import calculate
from preflight import Unavailable, catalog_check, emit, outcome, run
from readiness import evaluate


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for command, argument in (("validate", "config"), ("preflight", "config"), ("gas", "inputs"),
                              ("readiness", "inputs"), ("catalog-check", "rpc_ref")):
        commands.add_parser(command).add_argument(argument)
    publish = commands.add_parser("package")
    for name in ("bundle", "report", "output"):
        publish.add_argument(name)
    publish.add_argument("--kind", choices=KINDS, required=True)
    publish.add_argument("--governance")
    publish.add_argument("--identities")
    publish.add_argument("--viewer-report")
    publish.add_argument("--capture")
    publish.add_argument("--expectation")
    args = parser.parse_args()
    if args.command == "preflight":
        return emit(run(args.config))
    try:
        if args.command == "validate":
            config = load_config(args.config)
            result = {"status": "DEPLOYMENT_CONFIG_PASSED", "network": config["network"],
                      "mode": config["executionMode"], "chainId": config["chainId"]}
        elif args.command == "catalog-check":
            require(matches(args.rpc_ref, ENV), "catalog RPC argument must be an environment reference")
            try:
                return emit(outcome("PREFLIGHT_PASSED", catalog_check(args.rpc_ref), "Official code presence checked"))
            except Unavailable as exc:
                return emit(outcome("PREFLIGHT_UNVERIFIED", {}, str(exc)))
            except Invalid as exc:
                return emit(outcome("PREFLIGHT_BLOCKED", {}, str(exc)))
        elif args.command == "gas":
            result = calculate(read_json(args.inputs))
        elif args.command == "readiness":
            result = evaluate(read_json(args.inputs))
        else:
            result = package(args.bundle, args.report, args.output, args.kind,
                             args.governance, args.identities, args.viewer_report,
                             capture=args.capture, expectation=args.expectation)
        print(json.dumps(result, sort_keys=True))
        if result["status"] == "SPONSOR_INTEGRATION_PENDING":
            return 2
        return 0
    except Invalid as exc:
        print(json.dumps({"status": "BLOCKED", "reason": str(exc)}))
    except (ValueError, OSError, RecursionError) as exc:
        print(json.dumps({"status": "BLOCKED", "reason": type(exc).__name__}))
    return 1


if __name__ == "__main__":
    raise SystemExit(main())

