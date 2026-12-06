"""Deployment configuration and U2 manifest cross-checks."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CATALOG = ROOT / "deployment/sepolia-catalog.v1.json"
NETWORKS = {"local-anvil": 31337, "sepolia": 11155111}
MODES = {"native-reference", "contract-backed", "governed-contract-backed"}
BINDING_FIELDS = {
    "poolManager": "poolManager", "deploymentAuthority": "authority",
    "marketHook": "hook", "swapRouter": "router",
    "settlementCustodian": "vault", "shockVault": "vault",
    "gc": "gc", "raw": "raw", "part": "part",
}
PROTOCOL_FIELDS = {"governedMarketAdapter", "basicFactory"}
ADDR = r"0x[0-9a-fA-F]{40}"
HASH = r"0x[0-9a-fA-F]{64}"
ENV = r"AGENTCAPITAL_[A-Z][A-Z0-9_]{0,79}"


class Invalid(ValueError):
    pass


def require(condition, message):
    if not condition:
        raise Invalid(message)


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON key")
        result[key] = value
    return result


def parse_json(data):
    def bad_constant(_value):
        raise Invalid("non-finite JSON number")
    return json.loads(data, object_pairs_hook=unique_object, parse_constant=bad_constant)


def read_json(path, limit=2 * 1024 * 1024):
    with Path(path).open("rb") as stream:
        data = stream.read(limit + 1)
    require(len(data) <= limit, "JSON file exceeds size limit")
    return parse_json(data)


def fields(value, names, label):
    require(isinstance(value, dict) and value.keys() == set(names.split()),
            f"{label}: missing or unknown fields")


def matches(value, pattern):
    return isinstance(value, str) and re.fullmatch(pattern, value) is not None


def address(value):
    return matches(value, ADDR) and int(value, 16) != 0


def positive(value, low=1, high=10**20):
    return type(value) is int and low <= value <= high


def path_value(value):
    return isinstance(value, str) and bool(value.strip()) and not any(ord(c) < 32 for c in value)


def at(config_path, value):
    return (Path(config_path).resolve().parent / value).resolve()


def separate(left, right):
    return left != right and left not in right.parents and right not in left.parents


def check_manifest(cfg, manifest):
    require(isinstance(manifest, dict), "deployment manifest must be an object")
    binding = manifest.get("binding")
    require(isinstance(binding, dict), "deployment binding missing")
    require(type(binding.get("chainId")) is int and binding["chainId"] == cfg["chainId"],
            "deployment binding chain mismatch")
    for key in ("attemptId", "bindingDigest"):
        require(matches(manifest.get(key), HASH)
                and manifest[key].lower() == cfg["identity"][key].lower(),
                f"deployment {key} mismatch")
    require(matches(binding.get("attemptId"), HASH)
            and binding["attemptId"].lower() == manifest["attemptId"].lower(),
            "binding attempt mismatch")
    for name, bound in BINDING_FIELDS.items():
        require(address(binding.get(bound))
                and binding[bound].lower() == cfg["contracts"][name].lower(),
                f"deployment address mismatch: {name}")
    roles = {"owner": manifest.get("owner"), "swapOperator": binding.get("swapOperator"),
             "shockOperator": binding.get("shockOperator")}
    for role, signer in cfg["signers"].items():
        require(address(roles[role]) and roles[role].lower() == signer["address"].lower(),
                f"deployment signer mismatch: {role}")


def load_config(path):
    cfg = read_json(path)
    fields(cfg, "format network chainId executionMode rpcRef catalog contracts ens signers "
           "identity policy paths", "config")
    require(cfg["format"] == "agentcapital-deployment/v1", "unsupported configuration version")
    network, mode = cfg["network"], cfg["executionMode"]
    require(isinstance(network, str) and network in NETWORKS
            and type(cfg["chainId"]) is int and cfg["chainId"] == NETWORKS[network],
            "unsupported network or wrong chain ID")
    require(isinstance(mode, str) and mode in MODES, "unsupported execution mode")
    local, native = network == "local-anvil", mode == "native-reference"
    governed = mode == "governed-contract-backed"
    require(not (local and governed), "v1 has no pinned local governance catalog")
    require(not native or local, "native-reference requires local-anvil profile")
    require(cfg["rpcRef"] is None if native else matches(cfg["rpcRef"], ENV),
            "invalid RPC environment reference")
    catalog = read_json(CATALOG)
    require(cfg["catalog"] == (None if local else catalog["id"]), "unexpected protocol catalog")
    contracts = cfg["contracts"]
    fields(contracts, " ".join(sorted(BINDING_FIELDS.keys() | PROTOCOL_FIELDS)), "contracts")
    for name, value in contracts.items():
        needed = not native and (name in BINDING_FIELDS or governed)
        require(address(value) if needed else value is None, f"invalid contract field: {name}")
    if not native:
        require(contracts["settlementCustodian"].lower() == contracts["shockVault"].lower(),
                "U2 requires the shock vault to be the settlement custodian")
    if not local:
        require(contracts["poolManager"].lower() == catalog["addresses"]["poolManager"].lower(),
                "PoolManager differs from the pinned catalog")
    if governed:
        require(contracts["basicFactory"].lower() == catalog["addresses"]["basicFactory"].lower(),
                "BasicFactory differs from the pinned catalog")

    ens = cfg["ens"]
    if ens is not None:
        fields(ens, "chainId universalResolver rootRegistry", "ENS")
        require(not local and type(ens["chainId"]) is int and ens["chainId"] == cfg["chainId"],
                "unsupported ENS chain")
        for key, alias in (("universalResolver", "ensUniversalResolver"),
                           ("rootRegistry", "ensRootRegistry")):
            require(address(ens[key]) and ens[key].lower() == catalog["addresses"][alias].lower(),
                    f"ENS address differs from catalog: {key}")

    signers = cfg["signers"]
    fields(signers, "" if native else "owner swapOperator shockOperator", "signers")
    for signer in signers.values():
        fields(signer, "kind ref address", "signer")
        require(signer["kind"] in (("anvil-development", "keystore", "remote")
                                   if local else ("keystore", "remote"))
                and matches(signer["ref"], ENV) and address(signer["address"]),
                "invalid or missing protected signer reference")
    require(len({s["address"].lower() for s in signers.values()}) == len(signers),
            "signer roles require distinct addresses")

    fields(cfg["identity"], "attemptId bindingDigest", "identity")
    for name, value in cfg["identity"].items():
        require(value is None if native else matches(value, HASH) and int(value, 16) != 0,
                f"invalid identity reference: {name}")
    policy = cfg["policy"]
    fields(policy, "confirmations deadlineBlocks txTimeoutSeconds rpcTimeoutSeconds minimumSignerWei minimumFreeBytes",
           "policy")
    caps = {"confirmations": 1000, "deadlineBlocks": 100000, "txTimeoutSeconds": 86400,
            "rpcTimeoutSeconds": 60, "minimumSignerWei": 10**21, "minimumFreeBytes": 10**15}
    for name, upper in caps.items():
        require(positive(policy[name], high=upper), f"invalid policy: {name}")
    require(policy["deadlineBlocks"] > policy["confirmations"], "deadline too short")
    require(policy["txTimeoutSeconds"] >= policy["rpcTimeoutSeconds"], "transaction timeout too short")

    paths = cfg["paths"]
    fields(paths, "manifest evidence journal", "paths")
    require(path_value(paths["evidence"]) and path_value(paths["journal"]), "invalid runtime paths")
    require(separate(at(path, paths["evidence"]), at(path, paths["journal"])),
            "evidence and journal directories overlap")
    if native:
        require(paths["manifest"] is None, "native-reference has no deployment manifest")
    else:
        require(path_value(paths["manifest"]), "missing deployment manifest path")
        manifest_path = at(path, paths["manifest"])
        require(all(separate(manifest_path, at(path, paths[key])) for key in ("evidence", "journal")),
                "manifest overlaps writable runtime paths")
        check_manifest(cfg, read_json(manifest_path))
    return cfg

