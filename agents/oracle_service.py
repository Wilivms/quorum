import json
import sys
import time
from pathlib import Path

from agents import bip340, qrm1

ROOT = Path(__file__).resolve().parent.parent
MAX_PROPOSAL_GAP = 0.005


def load_keys(env_path: Path = ROOT / ".env") -> list[bytes]:
    vars_ = dict(l.strip().split("=", 1) for l in env_path.read_text().splitlines() if "=" in l)
    return [bytes.fromhex(vars_[f"ORACLE_KEY_{i}"]) for i in range(1, qrm1.SEATS + 1)]


class Oracle:
    def __init__(self, index: int, secret: bytes, fetch=qrm1.fetch_venues):
        self.index, self.secret, self.fetch = index, secret, fetch

    def endorse(self, usd: float, timestamp: int, now: int | None = None) -> bytes | None:
        now = now or int(time.time())
        if abs(now - timestamp) > 300:
            return None
        try:
            own = qrm1.consensus_price(self.fetch())
        except qrm1.Refusal:
            return None
        if abs(usd - own) / own > MAX_PROPOSAL_GAP:
            return None
        return qrm1.sign_envelope(qrm1.price_message(usd, timestamp), self.index, self.secret)


def collect(oracles: list[Oracle], usd: float, timestamp: int, now: int | None = None) -> dict:
    sigs = [(o.index, s) for o in oracles if (s := o.endorse(usd, timestamp, now)) is not None]
    if len(sigs) < qrm1.QUORUM:
        raise qrm1.Refusal(f"{len(sigs)} oracles sur {qrm1.QUORUM} requis ont endossé")
    chosen = sorted(sigs)[: qrm1.QUORUM]
    return {
        "price_e8": qrm1.price_value(usd),
        "timestamp": timestamp,
        "voters": [i for i, _ in chosen],
        "signatures": [s[1:].hex() for _, s in chosen],
        "pubkeys": [bip340.pubkey(o.secret).hex() for o in oracles],
    }


def run(out: Path = ROOT / "out" / "price_batch.json") -> dict:
    keys = load_keys()
    oracles = [Oracle(i, k) for i, k in enumerate(keys)]
    usd = qrm1.consensus_price(qrm1.fetch_venues())
    ts = int(time.time())
    batch = collect(oracles, qrm1.price_value(usd) / qrm1.SCALE, ts)
    out.parent.mkdir(exist_ok=True)
    out.write_text(json.dumps(batch, indent=2))
    return {k: v for k, v in batch.items() if k in ("price_e8", "timestamp", "voters")}


if __name__ == "__main__":
    print(run())
