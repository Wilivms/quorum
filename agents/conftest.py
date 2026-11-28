import pytest

from agents import advisor, supervisor


@pytest.fixture(autouse=True)
def journals(tmp_path, monkeypatch):
    monkeypatch.setattr(advisor, "JOURNAL", tmp_path / "advisor.jsonl")
    monkeypatch.setattr(supervisor, "JOURNAL", tmp_path / "supervisor.jsonl")
