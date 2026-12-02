"""Agent time and token usage per task, summed from the `finish` and `stop` events of the argani home.

A synchronous agent reports its time and tokens in its `finish`. A background agent's `finish`
(status async_launched) only marks the launch and names the task: the agent's time is the sum of its runs (a
`start` record to the next `stop` of the same agent_id, in reading order, so a run may span two files; a resumed
agent has several) and its tokens are the usage of its last `stop`.
"""

import json
import math
from datetime import datetime, timezone

from constants import (
    ASYNC_LAUNCHED_STATUS, EVENT_FILE_PATTERN, FINISH_EVENT, ISO_UTC_FORMAT, MILLISECONDS_PER_SECOND, MIN_COUNT,
    START_EVENT, STOP_EVENT, TOKEN_FIELDS,
)


def empty_usage():
    return {"agentMilliseconds": 0,
            "tokens": {**{name: 0 for name, _ in TOKEN_FIELDS}, "total": 0}}


def count(value):
    """A non-negative finite number as an int; anything else (bool, NaN, inf, negative, text) is 0."""

    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return 0

    return int(value) if math.isfinite(value) and value >= MIN_COUNT else 0


def timestamp_seconds(value):
    """The epoch seconds of a `ts` like 2026-11-28T02:44:28Z; None when it is not one."""

    try:
        return datetime.strptime(value, ISO_UTC_FORMAT).replace(tzinfo=timezone.utc).timestamp()
    except (TypeError, ValueError):
        return None


def event_records(path):
    """Every `finish`, `start` and `stop` record (a dict) of one events file, read line by line; malformed lines are skipped."""

    with path.open(encoding="utf-8", errors="replace") as handle:
        for line in handle:
            try:
                record = json.loads(line)
            except (ValueError, RecursionError):
                continue

            if isinstance(record, dict) and record.get("event") in (FINISH_EVENT, START_EVENT, STOP_EVENT):
                yield record


def add_tokens(tokens, raw):
    raw = raw if isinstance(raw, dict) else {}

    for name, key in TOKEN_FIELDS:
        tokens[name] += count(raw.get(key))


def file_events(path):
    """One events file as {"totals": {(project, slug): usage} of its synchronous finishes (`total` is filled in
    by the reader), "launches": [(agent_id, (project, slug))], "lifecycle": [(event, agent_id, ts seconds)] of its
    start and stop records in file order, "stops": {agent_id: usage of its last stop}}."""

    events = {"totals": {}, "launches": [], "lifecycle": [], "stops": {}}

    for record in event_records(path):
        if record["event"] in (START_EVENT, STOP_EVENT):
            if isinstance(record.get("agent_id"), str):
                events["lifecycle"].append((record["event"], record["agent_id"], timestamp_seconds(record.get("ts"))))

                if record["event"] == STOP_EVENT:
                    events["stops"][record["agent_id"]] = record.get("usage")

            continue

        project, slug = record.get("project"), record.get("slug")

        if not isinstance(project, str) or not isinstance(slug, str):
            continue

        usage = events["totals"].setdefault((project, slug), empty_usage())

        if record.get("status") == ASYNC_LAUNCHED_STATUS:
            if isinstance(record.get("agent_id"), str):
                events["launches"].append((record["agent_id"], (project, slug)))

            continue

        usage["agentMilliseconds"] += count(record.get("duration_ms"))

        add_tokens(usage["tokens"], record.get("usage"))

    return events


def run_seconds(lifecycle):
    """{agent_id: seconds} summed over its runs: each start opens one, the next stop of that agent closes it.
    A start without a later stop (still running), a stop without a start and a run with a bad ts count nothing."""

    opened, seconds = {}, {}

    for event, agent_id, at in lifecycle:
        if event == START_EVENT:
            opened[agent_id] = at

            continue

        started = opened.pop(agent_id, None)

        if started is not None and at is not None:
            seconds[agent_id] = seconds.get(agent_id, 0) + max(at - started, 0)

    return seconds


def merge_usage(totals, task, usage):
    merged = totals.setdefault(task, empty_usage())

    merged["agentMilliseconds"] += usage["agentMilliseconds"]

    for name, _ in TOKEN_FIELDS:
        merged["tokens"][name] += usage["tokens"][name]


class UsageReader:
    """Sums usage over the events files, re-parsing a file only when its size or mtime changed."""

    def __init__(self):
        self._cache = {}  # (path, st_size, st_mtime_ns) -> file_events

    def usage_by_task(self, events_dir):
        """{(project, slug): usage} over all event files."""

        fresh = {}

        totals = {}

        launches, lifecycle, stops = [], [], {}

        for path in sorted(events_dir.glob(EVENT_FILE_PATTERN)):
            try:
                info = path.stat()

                key = (str(path), info.st_size, info.st_mtime_ns)

                fresh[key] = self._cache[key] if key in self._cache else file_events(path)
            except OSError:
                continue

            for task, usage in fresh[key]["totals"].items():
                merge_usage(totals, task, usage)

            launches += fresh[key]["launches"]

            lifecycle += fresh[key]["lifecycle"]

            stops.update(fresh[key]["stops"])

        seconds = run_seconds(lifecycle)  # a run may start in one file and stop in the next

        for agent_id, task in launches:
            usage = empty_usage()

            usage["agentMilliseconds"] = count(seconds.get(agent_id, 0) * MILLISECONDS_PER_SECOND)

            add_tokens(usage["tokens"], stops.get(agent_id))

            merge_usage(totals, task, usage)

        self._cache = fresh  # drops entries of changed or deleted files

        for usage in totals.values():
            tokens = usage["tokens"]

            tokens["total"] = sum(tokens[name] for name, _ in TOKEN_FIELDS)

        return totals
