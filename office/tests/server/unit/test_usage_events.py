import json
import math

import pytest

import usage_events


def finish(project="demo", slug="ship-report", duration=1000, usage=None, **extra):
    return {"event": "finish", "project": project, "slug": slug, "duration_ms": duration,
            "usage": usage if usage is not None else {"input_tokens": 1, "output_tokens": 2,
                                                      "cache_creation_input_tokens": 3, "cache_read_input_tokens": 4},
            **extra}


def write(folder, name, *lines):
    folder.mkdir(exist_ok=True)

    (folder / name).write_text("\n".join(line if isinstance(line, str) else json.dumps(line) for line in lines))


@pytest.mark.parametrize("value, expected", [(5, 5), (5.9, 5), (0, 0), (True, 0), (-1, 0), (math.nan, 0),
                                              (math.inf, 0), ("7", 0), (None, 0), ([1], 0)])
def test_count_accepts_only_non_negative_finite_numbers(value, expected):
    assert usage_events.count(value) == expected


def test_sums_finish_events_of_all_files_per_task(tmp_path):
    write(tmp_path, "2026-01-01.jsonl", finish(), finish(duration=500), finish(slug="other"))

    write(tmp_path, "2026-11-24.jsonl", finish(project="x"), finish())

    totals = usage_events.UsageReader().usage_by_task(tmp_path)

    assert totals[("demo", "ship-report")] == {
        "agentMilliseconds": 2500, "tokens": {"input": 3, "output": 6, "cacheCreation": 9, "cacheRead": 12, "total": 30}}

    assert set(totals) == {("demo", "ship-report"), ("demo", "other"), ("x", "ship-report")}


def test_ignores_everything_that_is_not_a_clean_finish(tmp_path):
    write(tmp_path, "a.jsonl", "not json", "[1]", "", '{"event": "spawn", "project": "demo", "slug": "s"}',
          finish(project=None), finish(slug=3), "[" * 100000, '{"event": "finish", "project": "demo", "slug": "s"}',
          '{"event": "finish", "project": "demo", "slug": "s", "usage": "x", "duration_ms": NaN}',
          finish(slug="s", duration=True, usage={"input_tokens": -4, "output_tokens": math.inf, "cache_read_input_tokens": "9"}))

    (tmp_path / "unreadable.jsonl").mkdir()

    assert usage_events.UsageReader().usage_by_task(tmp_path) == {("demo", "s"): usage_events.empty_usage()}


def test_missing_events_folder_is_empty(tmp_path):
    assert usage_events.UsageReader().usage_by_task(tmp_path / "none") == {}


def test_unchanged_files_are_not_read_again_and_an_appended_line_is_picked_up(tmp_path, monkeypatch):
    write(tmp_path, "a.jsonl", finish())

    write(tmp_path, "b.jsonl", finish(slug="other"))

    reader = usage_events.UsageReader()

    opened = []

    real_open = type(tmp_path).open

    monkeypatch.setattr(type(tmp_path), "open", lambda self, *a, **k: opened.append(self.name) or real_open(self, *a, **k))

    first = reader.usage_by_task(tmp_path)

    assert sorted(opened) == ["a.jsonl", "b.jsonl"]

    opened.clear()

    assert reader.usage_by_task(tmp_path) == first

    assert opened == []

    with (tmp_path / "a.jsonl").open("a") as handle:
        handle.write("\n" + json.dumps(finish(duration=500)))

    opened.clear()

    assert reader.usage_by_task(tmp_path)[("demo", "ship-report")]["agentMilliseconds"] == 1500

    assert opened == ["a.jsonl"]


def test_a_deleted_file_leaves_the_sums_and_the_cache(tmp_path):
    write(tmp_path, "a.jsonl", finish())

    reader = usage_events.UsageReader()

    reader.usage_by_task(tmp_path)

    (tmp_path / "a.jsonl").unlink()

    assert reader.usage_by_task(tmp_path) == {}

    assert reader._cache == {}


def test_a_file_that_vanishes_after_the_glob_is_skipped(tmp_path, monkeypatch):
    write(tmp_path, "a.jsonl", finish())

    real_glob = type(tmp_path).glob

    monkeypatch.setattr(type(tmp_path), "glob", lambda self, pattern: [*real_glob(self, pattern), self / "gone.jsonl"])

    assert set(usage_events.UsageReader().usage_by_task(tmp_path)) == {("demo", "ship-report")}


TOKENS = {"input_tokens": 10, "output_tokens": 20, "cache_creation_input_tokens": 30, "cache_read_input_tokens": 40}


def launched(agent_id="agent-1", **extra):
    return finish(duration=35, usage={"input_tokens": 99}, status="async_launched", agent_id=agent_id, **extra)


def started(ts, agent_id="agent-1"):
    return {"event": "start", "agent_id": agent_id, "ts": ts}


def stopped(ts, agent_id="agent-1", **extra):
    return {"event": "stop", "agent_id": agent_id, "ts": ts, **extra}


def milliseconds(totals, task=("demo", "ship-report")):
    return totals[task]["agentMilliseconds"]


def test_a_background_agent_counts_its_run_with_the_usage_of_its_stop(tmp_path):
    write(tmp_path, "a.jsonl", started("2026-11-28T02:44:28Z"), launched(), stopped("2026-11-28T02:54:21Z", usage=TOKENS))

    assert usage_events.UsageReader().usage_by_task(tmp_path) == {("demo", "ship-report"): {
        "agentMilliseconds": 593000, "tokens": {"input": 10, "output": 20, "cacheCreation": 30, "cacheRead": 40, "total": 100}}}


def test_a_resumed_agent_counts_its_runs_and_not_the_gap_and_its_last_stop_gives_the_tokens(tmp_path):
    write(tmp_path, "a.jsonl", started("2026-11-27T15:44:45Z"), launched(), stopped("2026-11-27T15:51:13Z", usage={"input_tokens": 1}),
          started("2026-11-27T16:26:00Z"), stopped("2026-11-27T16:26:51Z", usage=TOKENS))

    totals = usage_events.UsageReader().usage_by_task(tmp_path)

    assert milliseconds(totals) == (388 + 51) * 1000

    assert totals[("demo", "ship-report")]["tokens"]["total"] == 100


def test_a_run_still_open_counts_nothing_and_a_stop_without_a_start_counts_nothing(tmp_path):
    write(tmp_path, "a.jsonl", launched(), stopped("2026-11-28T02:54:21Z"), started("2026-11-28T03:00:00Z"),
          launched(agent_id="agent-2"), started("2026-11-28T03:00:00Z", agent_id="agent-2"))

    assert milliseconds(usage_events.UsageReader().usage_by_task(tmp_path)) == 0


def test_a_run_split_over_two_files_is_counted_and_unchanged_files_stay_cached(tmp_path, monkeypatch):
    write(tmp_path, "2026-11-28.jsonl", started("2026-11-28T23:59:00Z"), launched())

    reader = usage_events.UsageReader()

    assert milliseconds(reader.usage_by_task(tmp_path)) == 0

    write(tmp_path, "2026-11-29.jsonl", stopped("2026-11-29T00:01:00Z", usage=TOKENS))

    opened = []

    real_open = type(tmp_path).open

    monkeypatch.setattr(type(tmp_path), "open", lambda self, *a, **k: opened.append(self.name) or real_open(self, *a, **k))

    assert milliseconds(reader.usage_by_task(tmp_path)) == 120000

    assert opened == ["2026-11-29.jsonl"]


def test_a_synchronous_finish_is_unchanged_and_agents_without_a_launch_finish_count_nothing(tmp_path):
    write(tmp_path, "a.jsonl", started("2026-11-28T02:44:28Z"), stopped("2026-11-28T02:54:21Z"),
          finish(duration=1000, status="completed", agent_id="agent-1"))

    totals = usage_events.UsageReader().usage_by_task(tmp_path)

    assert milliseconds(totals) == 1000

    assert totals[("demo", "ship-report")]["tokens"]["total"] == 10


@pytest.mark.parametrize("start_ts, stop_ts", [("2026-11-28T02:54:21Z", "2026-11-28T02:44:28Z"), ("junk", "2026-11-28T02:54:21Z"),
                                                ("2026-11-28T02:44:28Z", None), (None, None), (5, "2026-11-28T02:54:21Z")])
def test_bad_timestamps_or_a_negative_difference_give_no_time(tmp_path, start_ts, stop_ts):
    write(tmp_path, "a.jsonl", launched(), started(start_ts), stopped(stop_ts, usage=TOKENS))

    totals = usage_events.UsageReader().usage_by_task(tmp_path)

    assert milliseconds(totals) == 0

    assert totals[("demo", "ship-report")]["tokens"]["total"] == 100


def test_records_with_bad_ids_or_without_a_partner_give_nothing(tmp_path):
    write(tmp_path, "a.jsonl", launched(agent_id=None), launched(agent_id=["x"]), launched(agent_id="lonely"),
          started("2026-11-28T02:44:28Z", agent_id=None), stopped("2026-11-28T02:54:21Z", agent_id=None, usage=TOKENS),
          stopped("2026-11-28T02:54:21Z", agent_id="other", usage=TOKENS), stopped("2026-11-28T02:54:21Z", agent_id=3),
          launched(project=None))

    assert usage_events.UsageReader().usage_by_task(tmp_path) == {("demo", "ship-report"): usage_events.empty_usage()}

