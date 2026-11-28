import datetime as dt
import json
import math
from dataclasses import asdict, dataclass

import numpy as np

from agents import data

WINDOW = 30
FLOOR_CALM, FLOOR_WAVE = 0.80, 0.60
WAVE_THRESHOLD = 0.25
PUT_COLLATERAL_H = 0.6
CALL_COLLATERAL_START_H = 0.4
TARGET_GAIN = 0.01
DECAY = 2 ** (-0.5 / 12)
EMISSION_START = dt.date(2022, 5, 7)
EMISSION_INITIAL_KAS_PER_SEC = 440.0
CAP_BOUNDS = (0.80, 3.0)


def emission_per_day(date: dt.date) -> float:
    months = int((date - EMISSION_START).days / 30.4375)
    return EMISSION_INITIAL_KAS_PER_SEC * 2 ** (-months / 12) * 86400


def h_series(dates: list[str], hashrate_ph: np.ndarray) -> np.ndarray:
    e = np.array([emission_per_day(dt.date.fromisoformat(d)) for d in dates])
    return e / (hashrate_ph * 10)


@dataclass
class Series:
    dates: list[str]
    price: np.ndarray
    hashrate: np.ndarray
    h: np.ndarray

    @property
    def hashprice(self) -> np.ndarray:
        return self.h * self.price


def fill_gaps(values: dict[str, float]) -> dict[str, float]:
    days = sorted(values)
    start, end = dt.date.fromisoformat(days[0]), dt.date.fromisoformat(days[-1])
    out = dict(values)
    d = start
    while d <= end:
        key = d.isoformat()
        if key not in out:
            prev = (d - dt.timedelta(days=1)).isoformat()
            nxt_day = d + dt.timedelta(days=1)
            while nxt_day.isoformat() not in out:
                nxt_day += dt.timedelta(days=1)
            span = (nxt_day - d).days + 1
            out[key] = math.exp(math.log(out[prev]) + (math.log(out[nxt_day.isoformat()]) - math.log(out[prev])) / span)
        d += dt.timedelta(days=1)
    return out


def load() -> Series:
    prices = fill_gaps(dict(data.read_csv(data.DATA / "kas_usd_daily.csv")[1:]))
    hashrate = fill_gaps(dict(data.read_csv(data.DATA / "kas_hashrate_daily.csv")))
    dates = sorted(set(prices) & set(hashrate))
    p = np.array([prices[d] for d in dates])
    hr = np.array([hashrate[d] for d in dates])
    return Series(dates, p, hr, h_series(dates, hr))


def is_wave(hashrate: np.ndarray, i: int) -> bool:
    return i >= WINDOW and hashrate[i] / hashrate[i - WINDOW] - 1 > WAVE_THRESHOLD


def payoffs(r: np.ndarray, q: np.ndarray, floor: float, cap: float) -> tuple[np.ndarray, np.ndarray]:
    put = DECAY * np.maximum(floor - r, 0) / q
    call = DECAY * np.maximum(r - cap, 0) / q
    return put, call


def history_windows(s: Series) -> dict:
    n = len(s.price) - WINDOW
    hp, p = s.hashprice, s.price
    r, q, wave = np.empty(n), np.empty(n), np.empty(n, dtype=bool)
    for i in range(n):
        base = hp[i] * DECAY
        r[i] = hp[i + 1 : i + WINDOW + 1].mean() / base
        q[i] = p[i + 1 : i + WINDOW + 1].mean() / p[i]
        wave[i] = is_wave(s.hashrate, i)
    return {"r": r, "q": q, "wave": wave}


def vault_gain(r, q, floor, cap) -> float:
    put, call = payoffs(r, q, floor, cap)
    return float((call - put).mean() / PUT_COLLATERAL_H)


def solve_cap(gain_fn, target=TARGET_GAIN) -> float:
    lo, hi = CAP_BOUNDS
    if gain_fn(hi) > target:
        return hi
    if gain_fn(lo) < target:
        return lo
    for _ in range(60):
        mid = (lo + hi) / 2
        if gain_fn(mid) > target:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


class JumpModel:
    def __init__(self, s: Series, k: float = 4.0):
        lr = np.diff(np.log(s.price))
        med = np.median(lr)
        mad = 1.4826 * np.median(np.abs(lr - med))
        jumps = np.abs(lr - med) > k * mad
        self.mu = float(lr[~jumps].mean())
        self.sigma = float(lr[~jumps].std())
        self.lam = float(jumps.mean())
        self.mu_j = float(lr[jumps].mean()) if jumps.any() else 0.0
        self.sd_j = float(lr[jumps].std()) if jumps.sum() > 1 else 0.1
        lhr = np.diff(np.log(s.hashrate[-366:]))
        lp = np.diff(np.log(s.price[-366:]))
        c30 = np.log(s.hashrate[WINDOW:] / s.hashrate[:-WINDOW])
        p30 = np.log(s.price[WINDOW:] / s.price[:-WINDOW])
        recent = slice(-365, None)
        self.beta = float(np.clip(np.polyfit(p30[recent], c30[recent], 1)[0], 0.0, 0.5))
        resid = lhr - self.beta * lp
        self.hr_drift = float(resid.mean())
        self.hr_sigma = float(resid.std())

    def windows(self, s: Series, n: int = 20000, seed: int = 7) -> dict:
        g = np.random.default_rng(seed)
        jump_hit = g.random((n, WINDOW)) < self.lam
        ret = (self.mu + self.sigma * g.standard_normal((n, WINDOW))
               + jump_hit * (self.mu_j + self.sd_j * g.standard_normal((n, WINDOW))))
        lnp = np.cumsum(ret, axis=1)
        resid = self.hr_drift + self.hr_sigma * g.standard_normal((n, WINDOW))
        lnhr = np.cumsum(self.beta * ret + resid, axis=1)
        emission_decay = 2 ** (-np.arange(1, WINDOW + 1) / 365 / 1.0)
        pr = np.exp(lnp)
        rel_h = emission_decay / np.exp(lnhr)
        r = (rel_h * pr).mean(axis=1) / DECAY
        q = pr.mean(axis=1)
        return {"r": r, "q": q, "wave": np.zeros(n, dtype=bool)}


def cap_for(win: dict, floor: float) -> float:
    return solve_cap(lambda c: vault_gain(win["r"], win["q"], floor, c))


def coverage(win: dict, floor: float, cap: float) -> float:
    put, call = payoffs(win["r"], win["q"], floor, cap)
    return float(put.max())


def miner_stats(win: dict, floor: float, cap: float) -> dict:
    put, call = payoffs(win["r"], win["q"], floor, cap)
    revenue = DECAY * win["r"] / win["q"]
    hedged = np.minimum(np.maximum(win["r"], floor), cap)
    return {
        "worst_month_unhedged": float(win["r"].min()),
        "worst_month_hedged": float(hedged.min()),
        "cost_share_of_revenue": float((call - put).mean() / revenue.mean()),
        "windows": int(len(win["r"])),
    }


@dataclass
class Plan:
    date: str
    price_usd: float
    h_kas: float
    hashprice_usd: float
    regime: str
    base_usd: float
    floor_ratio: float
    cap_ratio: float
    cap_history: float
    cap_model: float
    floor_usd: float
    cap_usd: float
    put_collateral_kas: float
    call_collateral_start_kas: float
    max_put_payoff_h: float
    worst_history_gain: float
    note: str


def plan(s: Series | None = None, at: int = -1) -> Plan:
    s = s or load()
    i = len(s.price) + at if at < 0 else at
    sub = Series(s.dates[: i + 1], s.price[: i + 1], s.hashrate[: i + 1], s.h[: i + 1])
    wave = is_wave(sub.hashrate, i)
    floor = FLOOR_WAVE if wave else FLOOR_CALM
    hist = history_windows(sub)
    keep = hist["wave"] == wave
    hist_sel = {k: v[keep] for k, v in hist.items()}
    model_win = JumpModel(sub).windows(sub)
    cap_hist = cap_for(hist_sel, floor)
    cap_model = cap_for(model_win, floor)
    cap = min(cap_hist, cap_model)
    base = float(sub.hashprice[i] * DECAY)
    gains = [vault_gain(hist_sel["r"], hist_sel["q"], floor, cap), vault_gain(model_win["r"], model_win["q"], floor, cap)]
    return Plan(
        date=sub.dates[i], price_usd=float(sub.price[i]), h_kas=float(sub.h[i]), hashprice_usd=float(sub.hashprice[i]),
        regime="wave" if wave else "calm", base_usd=base, floor_ratio=floor, cap_ratio=cap,
        cap_history=cap_hist, cap_model=cap_model, floor_usd=base * floor, cap_usd=base * cap,
        put_collateral_kas=PUT_COLLATERAL_H * float(sub.h[i]),
        call_collateral_start_kas=CALL_COLLATERAL_START_H * float(sub.h[i]),
        max_put_payoff_h=coverage(hist_sel, floor, cap),
        worst_history_gain=min(gains),
        note="cap = min(historique, modèle) ; pertes comptées en KAS au prix moyen de règlement",
    )


if __name__ == "__main__":
    print(json.dumps(asdict(plan()), indent=2, ensure_ascii=False))
