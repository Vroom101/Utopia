"""Integer gas accounting with exact decimal test ETH conversion."""
from decimal import Decimal, ROUND_CEILING, localcontext

from config import matches, positive, require

CLASSES = {"deployment": None, "marketInit": None, "admission": None,
           "swap": "swaps", "shock": "shocks", "completion": None,
           "accountProvision": "governedAccounts", "governanceConfig": "governedAccounts",
           "governedOverhead": "governedOperations", "ensIdentity": "ensIdentities"}
COUNTS = set(CLASSES.values()) - {None} | {"agents"}


def calculate(value):
    require(isinstance(value, dict) and value.keys() == {"counts", "gasPerOperation", "priceGwei", "contingencyPercent"},
            "invalid gas inputs")
    counts, units = value["counts"], value["gasPerOperation"]
    require(isinstance(counts, dict) and counts.keys() == COUNTS
            and all(positive(n, 0, 10**7) for n in counts.values()) and counts["agents"] > 0,
            "invalid operation counts")
    require(isinstance(units, dict) and units.keys() == CLASSES.keys()
            and all(n is None or positive(n, 0, 10**12) for n in units.values()), "invalid per-operation gas")
    require(matches(value["priceGwei"], r"[0-9]{1,7}(?:\.[0-9]{1,9})?")
            and positive(value["contingencyPercent"], 0, 1000), "invalid gas price or contingency")
    require(counts["governedOperations"] <= counts["swaps"] + counts["shocks"], "governed operations exceed settlements")
    subtotal, unknown = {}, []
    for key, count_key in CLASSES.items():
        count = counts[count_key] if count_key else 1
        if count and units[key] is None:
            unknown.append(key)
        else:
            subtotal[key] = count * (units[key] or 0)
    with localcontext() as ctx:
        ctx.prec = 50
        total = sum(subtotal.values())
        budget = int((Decimal(total) * (100 + value["contingencyPercent"]) / 100)
                     .to_integral_value(rounding=ROUND_CEILING))
        eth = Decimal(budget) * Decimal(value["priceGwei"]) / 10**9
    return {"counts": counts, "gasByClass": subtotal, "knownGas": total, "contingencyGasBudget": budget,
            "knownTestEthWithContingency": format(eth, "f"), "unknownGasClasses": unknown,
            "status": "PARTIAL_ESTIMATE" if unknown else "ESTIMATE"}

