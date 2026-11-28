import datetime as dt

from agents import data


class FakeResponse:
    def __init__(self, payload):
        self.payload = payload

    def raise_for_status(self):
        pass

    def json(self):
        return self.payload


def test_prices_exclude_current_day_and_take_close(monkeypatch):
    now = 1795867896
    today = now - now % 86400
    candles = [[str(today - 86400), "1", "0.0270", "0.03", "0.02", "0.0260", "1", "true"],
               [str(today), "1", "0.0999", "0.1", "0.02", "0.0260", "1", "false"]]
    monkeypatch.setattr(data.requests, "get", lambda *a, **k: FakeResponse(candles))
    rows = data.fetch_prices(start_ts=today - 86400, now=now)
    assert rows == [(data.utc_date(today - 86400), 0.0270)]


def test_hashrate_keeps_last_point_of_each_day_in_ph(monkeypatch):
    day = int(dt.datetime(2026, 11, 20, tzinfo=dt.timezone.utc).timestamp())
    points = [
        {"timestamp": (day + 7200) * 1000, "hashrate_kh": 2_000_000_000_000_000},
        {"timestamp": (day + 100) * 1000, "hashrate_kh": 1_000_000_000_000_000},
    ]
    monkeypatch.setattr(data.requests, "get", lambda *a, **k: FakeResponse(points))
    assert data.fetch_hashrate() == [("2026-11-20", 2000.0)]


def test_csv_roundtrip(tmp_path):
    p = tmp_path / "x.csv"
    data.write_csv(p, ("date", "v"), [("2026-01-01", 1.5)], "source")
    assert data.read_csv(p) == [("2026-01-01", 1.5)]
