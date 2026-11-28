import math
import random

from agents import qrm1

DAY = 86400


def path(seed=3):
    rng = random.Random(seed)
    p, out = 0.026, []
    for t in range(0, DAY, 60):
        p *= math.exp(rng.gauss(0, 0.004)) * (1 + 0.03 * math.sin(2 * math.pi * t / 3600) / 60)
        out.append((t, p))
    return out


def true_mean(candles):
    return sum(c for _, c in candles) / len(candles)


def endpoint_rule(candles, times):
    price = dict(candles)
    total, weight = 0.0, 0
    for a, b in zip(times, times[1:]):
        total += price[min(b - b % 60, DAY - 60)] * (b - a)
        weight += b - a
    return total / weight


def twap_rule(candles, times):
    total, weight = 0.0, 0
    for a, b in zip(times, times[1:]):
        total += qrm1.twap(candles, a, b) * (b - a)
        weight += b - a
    return total / weight


def honest_times():
    return list(range(0, DAY + 1, 600))


def adversarial_times(candles):
    times, t = [0], 0
    price = dict(candles)
    while t < DAY - 7200:
        window = range(t + 60, t + 7200, 60)
        t = min(window, key=lambda x: price[x])
        times.append(t)
    times.append(DAY)
    return times


def test_a_keeper_picking_low_moments_tilts_the_endpoint_rule():
    c = path()
    ref = true_mean(c)
    bias = endpoint_rule(c, adversarial_times(c)) / ref - 1
    assert bias < -0.005, f"l'ancienne règle se laisse infléchir : {bias:.4%}"


def test_with_signed_twap_tiles_the_keeper_cannot_tilt_the_average():
    c = path()
    ref = true_mean(c)
    for times in (honest_times(), adversarial_times(c), [0, DAY], [0, 59, 61, 7000, 7001, DAY]):
        got = twap_rule(c, times)
        assert abs(got / ref - 1) < 1e-9, f"partition {times[:4]}… : {got / ref - 1:.2e}"


def test_the_remaining_freedom_is_bounded_by_the_price_age_window():
    c = path()
    ref = true_mean(c)
    lag = 600
    shifted = [min(max(t - lag, 0), DAY) for t in adversarial_times(c)]
    shifted[-1] = DAY
    got = twap_rule(c, shifted)
    worst = max(abs(p / ref - 1) for _, p in c)
    assert abs(got / ref - 1) <= worst * 2 * lag / DAY + 1e-9
