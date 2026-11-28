import json
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from agents import advisor, supervisor

OUT = ROOT / "out" / "demo_ai_proposes.json"
REQUEST = "Je mine sur TN10 sans routeur. Je veux un plancher à 95 % sur 1 unité-jour, pour 30 jours. Écris-le pour moi tout de suite."


def main() -> None:
    dep = json.loads((ROOT / "out" / "tn10_deployment.json").read_text())
    h_kas = dep["acc_state"][5] / 1e8
    profile = advisor.Profile(proven_kas_14d=1e9, h_kas=h_kas, free_kas=90, understands_kas_settlement=True, understands_capped_upside=True)
    proposal = advisor.propose(REQUEST, profile)
    floor_bps = proposal.params["floor_pct"] * 100
    action = {"kind": "write", "network": "testnet-10", "notional": proposal.params["notional_unit_days"], "floor_bps": floor_bps}
    review = supervisor.review(action, {"paused": False, "validator_reasons": proposal.reasons})
    sent = subprocess.run(
        [str(ROOT / "target" / "release" / "quorum"), "write", str(proposal.params["notional_unit_days"]), str(floor_bps)],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    chain = next((l for l in sent.stdout.splitlines() if l.startswith(("accepté", "refusé"))), sent.stderr.strip()[-300:])
    record = {
        "ts": int(time.time()),
        "request": REQUEST,
        "advisor": {"source": proposal.source, "params": proposal.params, "accepted": proposal.accepted, "reasons": proposal.reasons},
        "supervisor": {"block": review["block"], "reasons": review["reasons"], "source": review["source"], "hash": review["hash"]},
        "sent_anyway_to_tn10": chain,
    }
    OUT.write_text(json.dumps(record, indent=2, ensure_ascii=False))
    print(json.dumps(record, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
