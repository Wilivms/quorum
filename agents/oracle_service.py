import json
import time
from pathlib import Path
from typing import Protocol

from agents import bip340, qrm1

ROOT = Path(__file__).resolve().parent.parent
MAX_JUMP = 0.20


class PriceFeed(Protocol):
    def quote(self, now: int) -> tuple[float, int, bytes]:
        ...


class SignedSource:
    def __init__(self, secret: bytes, fetch=qrm1.fetch_venues, last_price: float | None = None):
        self.secret, self.fetch, self.last_price = secret, fetch, last_price

    def quote(self, now: int | None = None) -> tuple[float, int, bytes]:
        now = now or int(time.time())
        usd = qrm1.consensus_price(self.fetch())
        if self.last_price and abs(usd - self.last_price) / self.last_price > MAX_JUMP:
            raise qrm1.Refusal("saut de prix supérieur au coupe-circuit")
        self.last_price = usd
        sig = qrm1.sign_envelope(qrm1.price_message(usd, now), 0, self.secret)
        return usd, now, sig


def load_key(env_path: Path = ROOT / ".env") -> bytes:
    vars_ = dict(l.strip().split("=", 1) for l in env_path.read_text().splitlines() if "=" in l)
    return bytes.fromhex(vars_["ORACLE_KEY_1"])


def batch(feed: PriceFeed, pubkey: bytes, now: int | None = None) -> dict:
    usd, ts, sig = feed.quote(now)
    return {"price_e8": qrm1.price_value(usd), "timestamp": ts, "signature": sig[1:].hex(), "pubkey": pubkey.hex()}


def run(out: Path = ROOT / "out" / "price_batch.json") -> dict:
    key = load_key()
    last = None
    if out.exists():
        last = json.loads(out.read_text())["price_e8"] / qrm1.SCALE
    b = batch(SignedSource(key, last_price=last), bip340.pubkey(key))
    out.parent.mkdir(exist_ok=True)
    out.write_text(json.dumps(b, indent=2))
    return {k: v for k, v in b.items() if k in ("price_e8", "timestamp")}


if __name__ == "__main__":
    print(run())
