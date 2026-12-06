"""Read-only RPC and local filesystem preflight."""
import json
import os
import re
import shutil
import sys
import tempfile
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

from config import CATALOG, HASH, Invalid, at, load_config, matches, parse_json, read_json, require

METHODS = {"eth_chainId", "eth_getBlockByNumber", "eth_getCode", "eth_getBalance", "eth_gasPrice"}


class Unavailable(Exception):
    pass


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class Rpc:
    def __init__(self, url, timeout, local=False):
        try:
            parsed = urlsplit(url)
            port = parsed.port
        except ValueError:
            raise Invalid("invalid RPC endpoint") from None
        require(not parsed.username and not parsed.password and not parsed.fragment
                and parsed.hostname and not any(c.isspace() or ord(c) < 32 for c in url),
                "invalid RPC endpoint")
        if local:
            require(parsed.scheme == "http" and parsed.hostname in {"127.0.0.1", "::1", "localhost"}
                    and port is not None, "local RPC requires explicit loopback HTTP port")
        else:
            require(parsed.scheme == "https", "public RPC requires HTTPS")
        self.url = url
        self.timeout = timeout
        self.opener = build_opener(NoRedirect())

    def call(self, method, *params):
        require(method in METHODS, "RPC method is outside the read-only allowlist")
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
        try:
            request = Request(self.url, body, {"Content-Type": "application/json"})
            with self.opener.open(request, timeout=self.timeout) as response:
                data = response.read(2 * 1024 * 1024 + 1)
            require(len(data) <= 2 * 1024 * 1024, "RPC response exceeds size limit")
            content = parse_json(data)
        except (OSError, ValueError) as exc:
            raise Unavailable(f"{method} unavailable ({type(exc).__name__})") from None
        if (not isinstance(content, dict) or content.get("jsonrpc") != "2.0"
                or content.get("id") != 1 or "error" in content or "result" not in content):
            raise Unavailable(f"{method} returned an unsuccessful JSON-RPC response")
        return content["result"]


def quantity(value):
    if not matches(value, r"0x(?:0|[1-9a-fA-F][0-9a-fA-F]{0,63})"):
        raise Unavailable("RPC returned an invalid quantity")
    return int(value, 16)


def chain_head(rpc, expected):
    actual = quantity(rpc.call("eth_chainId"))
    require(actual == expected, f"RPC chain mismatch: expected {expected}, got {actual}")
    block = rpc.call("eth_getBlockByNumber", "latest", False)
    if not isinstance(block, dict) or not matches(block.get("hash"), HASH):
        raise Unavailable("RPC did not return a usable block")
    tag = hex(quantity(block.get("number")))
    return tag, block


def check_code(rpc, addresses, tag, checks):
    cache = {}
    for name, addr in addresses.items():
        if addr is None:
            continue
        key = addr.lower()
        if key not in cache:
            cache[key] = rpc.call("eth_getCode", addr, tag)
        code = cache[key]
        require(matches(code, r"0x(?:[0-9a-fA-F]{2})+"), f"no usable contract bytecode: {name}")
        checks[name] = (len(code) - 2) // 2


def check_head(rpc, tag, block):
    current = rpc.call("eth_getBlockByNumber", tag, False)
    if not isinstance(current, dict) or current.get("hash") != block["hash"]:
        raise Unavailable("RPC block changed during preflight")


def catalog_check(env_ref):
    checks = {}
    catalog = read_json(CATALOG)
    url = os.environ.get(env_ref)
    if not url:
        raise Unavailable("RPC environment reference is unset")
    rpc = Rpc(url, 7)
    tag, block = chain_head(rpc, catalog["chainId"])
    check_code(rpc, catalog["addresses"], tag, checks)
    check_head(rpc, tag, block)
    return {"chainId": catalog["chainId"], "block": int(tag, 16), "blockHash": block["hash"],
            "codeBytes": checks, "gasPriceWei": quantity(rpc.call("eth_gasPrice"))}


def probe(path, minimum):
    require(path.is_dir(), "runtime directory must already exist")
    free = shutil.disk_usage(path).free
    require(free >= minimum, "runtime volume has insufficient free space")
    try:
        with tempfile.TemporaryFile(dir=path) as stream:
            stream.write(b"writable")
            stream.flush()
    except OSError:
        raise Invalid("runtime directory is not writable") from None
    return free


def run(path, rpc_factory=Rpc):
    checks = {}
    try:
        cfg = load_config(path)
        checks["configuration"] = "DEPLOYMENT_CONFIG_PASSED"
        for key in ("evidence", "journal"):
            checks[f"{key}FreeBytes"] = probe(at(path, cfg["paths"][key]), cfg["policy"]["minimumFreeBytes"])
        if cfg["executionMode"] == "native-reference":
            return outcome("PREFLIGHT_PASSED", checks, "Native-reference configuration and volumes checked")
        url = os.environ.get(cfg["rpcRef"])
        if not url:
            raise Unavailable("RPC environment reference is unset")
        rpc = rpc_factory(url, cfg["policy"]["rpcTimeoutSeconds"], cfg["network"] == "local-anvil")
        tag, block = chain_head(rpc, cfg["chainId"])
        checks.update({"chainId": cfg["chainId"], "block": int(tag, 16), "blockHash": block["hash"]})
        checks["gasPriceWei"] = quantity(rpc.call("eth_gasPrice"))
        if "baseFeePerGas" in block:
            checks["baseFeeWei"] = quantity(block["baseFeePerGas"])
        addresses = dict(cfg["contracts"])
        if cfg["executionMode"] == "governed-contract-backed":
            addresses["basicAccountImplementation"] = read_json(CATALOG)["addresses"]["basicAccountImplementation"]
        if cfg["ens"]:
            addresses.update({key: cfg["ens"][key] for key in ("universalResolver", "rootRegistry")})
        checks["codeBytes"] = {}
        check_code(rpc, addresses, tag, checks["codeBytes"])
        checks["signers"] = {}
        for role, signer in cfg["signers"].items():
            available = bool(os.environ.get(signer["ref"], "").strip())
            balance = quantity(rpc.call("eth_getBalance", signer["address"], tag))
            checks["signers"][role] = {"address": signer["address"], "balanceWei": balance,
                                       "referencePresent": available}
            require(available or signer["kind"] == "anvil-development", f"signer reference unavailable: {role}")
            require(balance >= cfg["policy"]["minimumSignerWei"], f"signer balance below minimum: {role}")
        check_head(rpc, tag, block)
        return outcome("PREFLIGHT_PASSED", checks, "Read-only checks passed")
    except Unavailable as exc:
        return outcome("PREFLIGHT_UNVERIFIED", checks, str(exc))
    except Invalid as exc:
        return outcome("PREFLIGHT_BLOCKED", checks, str(exc))
    except (OSError, ValueError) as exc:
        return outcome("PREFLIGHT_BLOCKED", checks, f"Configuration or storage error ({type(exc).__name__})")


def outcome(status, checks, summary):
    return {"status": status, "checks": checks, "summary": summary}


def emit(result):
    print(json.dumps(result, sort_keys=True))
    print(f"{result['status']} - {result['summary']}", file=sys.stderr)
    return {"PREFLIGHT_PASSED": 0, "PREFLIGHT_BLOCKED": 1, "PREFLIGHT_UNVERIFIED": 2}[result["status"]]

