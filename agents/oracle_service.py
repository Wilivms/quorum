import json
import time
from pathlib import Path
from typing import Protocol

from agents import bip340, qrm1

ROOT = Path(__file__).resolve().parent.parent
MAX_JUMP = 0.20
JUMP_WINDOW = 3600


class PriceFeed(Protocol):
    def quote(self, now: int) -> tuple[float, int, bytes]:
        ...


class SignedSource:
    def __init__(self, secret: bytes, fetch=qrm1.fetch_candles, last_price: float | None = None, last_ts: int | None = None):
        self.secret, self.fetch, self.last_price, self.last_ts = secret, fetch, last_price, last_ts

    def quote(self, now: int | None = None, start: int | None = None) -> tuple[float, int, bytes]:
        now = now or int(time.time())
        start = start if start is not None else now - 60
        if start >= now:
            raise qrm1.Refusal("intervalle vide")
        usd = qrm1.consensus_twap(self.fetch(start, now), start, now)
        if self.last_price:
            windows = max(1.0, (now - (self.last_ts or now)) / JUMP_WINDOW)
            if abs(usd - self.last_price) / self.last_price > MAX_JUMP * windows:
                raise qrm1.Refusal("saut de prix supérieur au coupe-circuit")
        self.last_price, self.last_ts = usd, now
        self.start = start
        sig = qrm1.sign_envelope(qrm1.price_message(usd, now, start=start), 0, self.secret)
        return usd, now, sig


def load_key(env_path: Path = ROOT / ".env") -> bytes:
    vars_ = dict(l.strip().split("=", 1) for l in env_path.read_text().splitlines() if "=" in l)
    return bytes.fromhex(vars_["ORACLE_KEY_1"])


def batch(feed: PriceFeed, pubkey: bytes, now: int | None = None, start: int | None = None) -> dict:
    usd, ts, sig = feed.quote(now, start)
    return {"price_e8": qrm1.price_value(usd), "timestamp": ts, "start": feed.start, "signature": sig[1:].hex(), "pubkey": pubkey.hex()}


def run(out: Path = ROOT / "out" / "price_batch.json") -> dict:
    key = load_key()
    last, last_ts = None, None
    if out.exists():
        prev = json.loads(out.read_text())
        last, last_ts = prev["price_e8"] / qrm1.SCALE, prev["timestamp"]
    start = None
    dep = ROOT / "out" / "tn10_deployment.json"
    if dep.exists():
        acc = json.loads(dep.read_text()).get("acc_state")
        if acc and len(acc) > 13 and acc[13] > 0:
            start = acc[13]
    b = batch(SignedSource(key, last_price=last, last_ts=last_ts), bip340.pubkey(key), start=start)
    out.parent.mkdir(exist_ok=True)
    out.write_text(json.dumps(b, indent=2))
    return {k: v for k, v in b.items() if k in ("price_e8", "timestamp", "start")}


if __name__ == "__main__":
    print(run())
