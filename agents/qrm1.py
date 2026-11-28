import hashlib
import statistics
import struct
import time

import requests

from agents import bip340

MAGIC = b"QRM1"
VERSION = 1
LANE_TN10 = b"tn10"
QUORUM, SEATS = 1, 1
FEED_PRICE = hashlib.sha256(b"quorum-feed:KAS$").digest()
MAX_DIVERGENCE = 0.01
MIN_VENUES = 3
MAX_AGE_SECONDS = 3600
SCALE = 10**8


class Refusal(Exception):
    pass


def record(feed: bytes, arg: int, value: int) -> bytes:
    return feed + struct.pack("<QQ", arg, value)


def message(lane: bytes, timestamp: int, records: list[bytes]) -> bytes:
    if len(lane) != 4 or not 1 <= len(records) <= 255 or any(len(r) != 48 for r in records):
        raise ValueError("enveloppe QRM1 mal formée")
    return MAGIC + bytes([VERSION]) + lane + struct.pack("<QB", timestamp, len(records)) + b"".join(records)


def digest(msg: bytes) -> bytes:
    return hashlib.sha256(msg).digest()


def sign_envelope(msg: bytes, oracle_index: int, secret: bytes) -> bytes:
    return bytes([oracle_index]) + bip340.sign(secret, digest(msg))


def assemble(msg: bytes, signatures: list[bytes]) -> bytes:
    return msg + bytes([len(signatures)]) + b"".join(signatures)


def parse(envelope: bytes) -> tuple[dict, list[tuple[int, bytes]]]:
    if envelope[:4] != MAGIC or envelope[4] != VERSION:
        raise Refusal("magic ou version inconnus")
    lane = envelope[5:9]
    ts, n = struct.unpack("<QB", envelope[9:18])
    end = 18 + 48 * n
    body = envelope[:end]
    records = [
        {"feed": body[18 + 48 * i : 18 + 48 * i + 32], **dict(zip(("arg", "value"), struct.unpack("<QQ", body[18 + 48 * i + 32 : 18 + 48 * (i + 1)])))}
        for i in range(n)
    ]
    count = envelope[end]
    sigs = [(envelope[end + 1 + 65 * i], envelope[end + 2 + 65 * i : end + 66 + 65 * i]) for i in range(count)]
    if len(envelope) != end + 1 + 65 * count:
        raise Refusal("longueur incohérente")
    return {"lane": lane, "timestamp": ts, "records": records, "body": body}, sigs


def verify(envelope: bytes, pubkeys: list[bytes], now: int, lane: bytes = LANE_TN10) -> dict:
    parsed, sigs = parse(envelope)
    if parsed["lane"] != lane:
        raise Refusal("mauvaise voie")
    if not 0 <= now - parsed["timestamp"] <= MAX_AGE_SECONDS:
        raise Refusal("enveloppe périmée ou datée du futur")
    d = digest(parsed["body"])
    valid = {i for i, s in sigs if i < len(pubkeys) and bip340.verify(pubkeys[i], d, s)}
    if len({i for i, _ in sigs}) != len(sigs):
        raise Refusal("signataire en double")
    if len(valid) < QUORUM:
        raise Refusal(f"{len(valid)} signatures valides sur {QUORUM} requises")
    return parsed


def price_value(usd: float) -> int:
    return round(usd * SCALE)


def fetch_venues(get=requests.get) -> dict[str, float]:
    sources = {
        "gate": ("https://api.gateio.ws/api/v4/spot/tickers", {"currency_pair": "KAS_USDT"}, lambda j: float(j[0]["last"])),
        "kucoin": ("https://api.kucoin.com/api/v1/market/orderbook/level1", {"symbol": "KAS-USDT"}, lambda j: float(j["data"]["price"])),
        "bybit": ("https://api.bybit.com/v5/market/tickers", {"category": "spot", "symbol": "KASUSDT"}, lambda j: float(j["result"]["list"][0]["lastPrice"])),
    }
    out = {}
    for name, (url, params, pick) in sources.items():
        try:
            r = get(url, params=params, timeout=10)
            r.raise_for_status()
            out[name] = pick(r.json())
        except Exception:
            continue
    return out


def consensus_price(venues: dict[str, float]) -> float:
    prices = [p for p in venues.values() if p > 0]
    if len(prices) < MIN_VENUES:
        raise Refusal(f"{len(prices)} places de cotation, {MIN_VENUES} requises")
    med = statistics.median(prices)
    if (max(prices) - min(prices)) / med > MAX_DIVERGENCE:
        raise Refusal("divergence entre les places de cotation")
    return med


def price_message(usd: float, timestamp: int | None = None, lane: bytes = LANE_TN10, start: int = 0) -> bytes:
    return message(lane, timestamp or int(time.time()), [record(FEED_PRICE, start, price_value(usd))])


def twap(candles: list[tuple[int, float]], start: int, end: int, candle_seconds: int = 60) -> float | None:
    weighted, total = 0.0, 0
    for t, close in candles:
        overlap = min(end, t + candle_seconds) - max(start, t)
        if overlap > 0:
            weighted += close * overlap
            total += overlap
    return weighted / total if total else None


def fetch_candles(start: int, end: int, get=requests.get) -> dict[str, list[tuple[int, float]]]:
    lo = start - start % 60 - 900
    out = {}
    try:
        r = get("https://api.gateio.ws/api/v4/spot/candlesticks", params={"currency_pair": "KAS_USDT", "interval": "1m", "from": lo, "to": end}, timeout=10)
        r.raise_for_status()
        out["gate"] = [(int(c[0]), float(c[2])) for c in r.json()]
    except Exception:
        pass
    try:
        r = get("https://api.kucoin.com/api/v1/market/candles", params={"type": "1min", "symbol": "KAS-USDT", "startAt": lo, "endAt": end}, timeout=10)
        r.raise_for_status()
        out["kucoin"] = [(int(c[0]), float(c[2])) for c in r.json()["data"]]
    except Exception:
        pass
    try:
        r = get("https://api.bybit.com/v5/market/kline", params={"category": "spot", "symbol": "KASUSDT", "interval": "1", "start": lo * 1000, "end": end * 1000}, timeout=10)
        r.raise_for_status()
        out["bybit"] = [(int(c[0]) // 1000, float(c[4])) for c in r.json()["result"]["list"]]
    except Exception:
        pass
    return out


def consensus_twap(candles_by_venue: dict[str, list[tuple[int, float]]], start: int, end: int) -> float:
    values = {}
    for v, c in candles_by_venue.items():
        p = twap(c, start, end)
        if p is None:
            before = [x for x in c if x[0] <= end]
            p = max(before)[1] if before else None
        if p is not None:
            values[v] = p
    return consensus_price(values)
