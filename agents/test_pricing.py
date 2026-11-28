import datetime as dt

import numpy as np
import pytest

from agents import pricing

SERIES = pricing.load()


def test_emission_matches_node_block_reward_of_28_nov():
    per_block = pricing.emission_per_day(dt.date(2026, 11, 28)) / 86400 / 10
    assert per_block == pytest.approx(1.94454365, rel=0.005)


def test_h_today_is_about_541_to_543_kas():
    assert 535 < SERIES.h[-1] < 550


def test_data_is_complete_and_recent():
    assert SERIES.dates[-1] >= "2026-11-27"
    days = [dt.date.fromisoformat(d) for d in SERIES.dates]
    assert all((b - a).days == 1 for a, b in zip(days, days[1:]))


def test_plan_calm_floor_and_cap_are_the_lowest_of_history_and_model():
    p = pricing.plan(SERIES)
    assert p.regime == "calm" and p.floor_ratio == 0.8
    assert p.cap_ratio == min(p.cap_history, p.cap_model)
    assert 1.0 < p.cap_ratio < 1.4


def test_vault_expected_gain_is_target_on_the_binding_side_and_not_below_on_the_other():
    p = pricing.plan(SERIES)
    hist = pricing.history_windows(SERIES)
    keep = ~hist["wave"]
    g = pricing.vault_gain(hist["r"][keep], hist["q"][keep], p.floor_ratio, p.cap_ratio)
    assert g >= pricing.TARGET_GAIN - 1e-9
    assert p.worst_history_gain >= pricing.TARGET_GAIN - 1e-9


def test_put_collateral_never_insufficient_on_history_and_not_at_point_two_h():
    hist = pricing.history_windows(SERIES)
    for wave, floor in ((False, 0.8), (True, 0.6)):
        sel = hist["wave"] == wave
        put, _ = pricing.payoffs(hist["r"][sel], hist["q"][sel], floor, 9)
        assert put.max() < pricing.PUT_COLLATERAL_H
    put, _ = pricing.payoffs(hist["r"][~hist["wave"]], hist["q"][~hist["wave"]], 0.8, 9)
    assert put.max() > 0.2


def test_wave_regime_uses_the_sixty_percent_floor():
    idx = next(i for i in range(len(SERIES.dates)) if pricing.is_wave(SERIES.hashrate, i) and i > 200)
    p = pricing.plan(SERIES, at=idx)
    assert p.regime == "wave" and p.floor_ratio == 0.6


def test_plan_is_deterministic():
    assert pricing.plan(SERIES) == pricing.plan(SERIES)


def test_losses_are_counted_in_kas_at_average_price():
    r, q = np.array([0.0]), np.array([0.5])
    put, _ = pricing.payoffs(r, q, 0.8, 1.1)
    assert put[0] == pytest.approx(1.6 * pricing.DECAY)


def test_gap_days_are_interpolated_in_log_space():
    out = pricing.fill_gaps({"2026-01-01": 1.0, "2026-01-03": 4.0})
    assert out["2026-01-02"] == pytest.approx(2.0)


def test_put_payoff_in_kas_matches_its_definition():
    h0, p0 = 540.0, 0.027
    hp0 = h0 * p0
    base = hp0 * pricing.DECAY
    r, q, floor = 0.5, 0.8, 0.8
    avg_hp, avg_p = r * base, q * p0
    put_kas = max(floor * base - avg_hp, 0) / avg_p
    put, _ = pricing.payoffs(np.array([r]), np.array([q]), floor, 9)
    assert put[0] * h0 == pytest.approx(put_kas)


def test_miner_stats_on_history_calm_regime():
    p = pricing.plan(SERIES)
    hist = pricing.history_windows(SERIES)
    sel = {k: v[~hist["wave"]] for k, v in hist.items()}
    st = pricing.miner_stats(sel, p.floor_ratio, p.cap_ratio)
    assert st["worst_month_hedged"] == pytest.approx(0.8)
    assert st["worst_month_unhedged"] < 0.8
    assert 0 < st["cost_share_of_revenue"] < 0.05
