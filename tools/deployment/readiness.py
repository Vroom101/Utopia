"""Presence and consistency checks over operator-supplied sponsor references."""
from urllib.parse import urlsplit

from config import CATALOG, HASH, address, fields, matches, read_json, require


def hash_ref(value):
    return matches(value, HASH) and int(value, 16) != 0


def https(value):
    if not isinstance(value, str) or any(c.isspace() for c in value):
        return False
    try:
        parsed = urlsplit(value)
        return parsed.scheme == "https" and bool(parsed.hostname) and not parsed.username and not parsed.password
    except ValueError:
        return False


def check_group(doc, rules):
    require(isinstance(doc, dict) and doc.keys() <= rules.keys(), "unknown sponsor evidence field")
    return [key for key, rule in rules.items() if not rule(doc.get(key))]


def evaluate(value):
    fields(value, "format chainId attemptId uniswap particle ens", "sponsor references")
    require(value["format"] == "agentcapital-sponsor-references/v1"
            and type(value["chainId"]) is int and value["chainId"] == 11155111,
            "unsupported sponsor reference format or network")
    catalog = read_json(CATALOG)["addresses"]

    def official(key):
        return lambda addr: address(addr) and addr.lower() == catalog[key].lower()

    uniswap = check_group(value["uniswap"], {
        "poolManager": official("poolManager"), "hook": address, "bindingDigest": hash_ref,
        "swapTx": hash_ref, "shockTx": hash_ref, "completionTx": hash_ref,
        "independentReportUrl": https,
        "verificationStatus": lambda status: status == "CONTRACT_BACKED_VERIFIED",
    })
    particle = check_group(value["particle"], {
        "basicFactory": official("basicFactory"), "basicAccount": address, "adapter": address,
        "operator": address, "reviewer": address, "mintTx": hash_ref, "configTx": hash_ref,
        "governedExecutionTx": hash_ref, "rejectedTx": hash_ref, "treasuryRequestTx": hash_ref,
        "treasuryReviewTx": hash_ref, "treasuryResolutionTx": hash_ref, "mandatoryPathReportUrl": https,
    })
    account, operator, reviewer = (value["particle"].get(k) for k in ("basicAccount", "operator", "reviewer"))
    if address(operator) and address(reviewer) and operator.lower() == reviewer.lower():
        particle.append("distinctOperatorAndReviewer")

    ens = check_group(value["ens"], {
        "universalResolver": official("ensUniversalResolver"), "name": lambda name: isinstance(name, str) and
        len(name) <= 255 and name.lower().endswith(".eth") and len(name.split(".")) >= 3,
        "resolvedAddress": address, "recordTx": hash_ref, "governedAccount": address,
        "resolutionEvidenceUrl": https, "authenticatedParticipantEvidenceUrl": https,
        "admittedRosterUrl": https, "liveDemoUrl": https,
    })
    associated = value["ens"].get("governedAccount")
    if address(account) and address(associated) and account.lower() != associated.lower():
        ens.append("accountAssociationMismatch")
    missing = {"common": [] if hash_ref(value["attemptId"]) else ["attemptId"],
               "uniswap": uniswap, "particle": particle, "ens": ens}
    return {"status": "SPONSOR_INTEGRATION_PENDING" if any(missing.values()) else "REFERENCES_PRESENT",
            "missingOrInvalid": missing, "validation": "REFERENCE_PRESENCE_ONLY"}

