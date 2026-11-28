import csv
import datetime as dt
import time
from pathlib import Path

import requests

GATE = "https://api.gateio.ws/api/v4/spot/candlesticks"
KASPA = "https://api.kaspa.org"
DATA = Path(__file__).resolve().parent.parent / "data"
DAY = 86400


def utc_date(ts: int) -> str:
    return dt.datetime.fromtimestamp(ts, dt.timezone.utc).strftime("%Y-%m-%d")


def fetch_prices(start_ts: int = 1679356800, now: int | None = None) -> list[tuple[str, float]]:
    now = now or int(time.time())
    today = now - now % DAY
    rows, cursor = {}, start_ts
    while cursor < today:
        end = min(cursor + 999 * DAY, today)
        r = requests.get(
            GATE,
            params={"currency_pair": "KAS_USDT", "interval": "1d", "from": cursor, "to": end},
            timeout=30,
        )
        r.raise_for_status()
        for c in r.json():
            ts = int(c[0])
            if ts < today:
                rows[utc_date(ts)] = float(c[2])
        cursor = end + DAY
    return sorted(rows.items())


def fetch_hashrate() -> list[tuple[str, float]]:
    r = requests.get(f"{KASPA}/info/hashrate/history", params={"resolution": "1d"}, timeout=60)
    r.raise_for_status()
    per_day = {}
    for p in sorted(r.json(), key=lambda p: p["timestamp"]):
        per_day[utc_date(p["timestamp"] // 1000)] = p["hashrate_kh"] / 1e12
    return sorted(per_day.items())


def fetch_block_reward() -> float:
    r = requests.get(f"{KASPA}/info/blockreward", params={"stringOnly": "false"}, timeout=30)
    r.raise_for_status()
    return float(r.json()["blockreward"])


def write_csv(path: Path, header: tuple[str, str], rows: list[tuple[str, float]], source: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", newline="") as f:
        f.write(f"# {source}\n")
        w = csv.writer(f)
        w.writerow(header)
        w.writerows(rows)


def read_csv(path: Path) -> list[tuple[str, float]]:
    with path.open() as f:
        lines = [l for l in f if not l.startswith("#")]
    return [(r[0], float(r[1])) for r in list(csv.reader(lines))[1:]]


def refresh() -> dict:
    stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    prices = fetch_prices()
    hashrate = fetch_hashrate()
    write_csv(
        DATA / "kas_usd_daily.csv", ("date", "close_usd"), prices,
        f"KAS/USDT clôture quotidienne UTC, Gate.io /spot/candlesticks, téléchargé le {stamp}, journée en cours exclue",
    )
    write_csv(
        DATA / "kas_hashrate_daily.csv", ("date", "hashrate_ph"), hashrate,
        f"Hashrate réseau Kaspa en PH/s, dernier point de chaque jour UTC, api.kaspa.org/info/hashrate/history, téléchargé le {stamp}",
    )
    return {"prices": len(prices), "hashrate": len(hashrate), "last_price_day": prices[-1][0], "last_hashrate_day": hashrate[-1][0]}


if __name__ == "__main__":
    print(refresh())
