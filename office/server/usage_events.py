"""Agent time and token usage per task, summed from the `finish` and `stop` events of the argani home.

A synchronous agent reports its time and tokens in its `finish`. A background agent's `finish`
(status async_launched) only marks the launch: its time is the stop's ts minus the finish's ts and its tokens
are the usage of the `stop` with the same agent_id, which may sit in a later file.
"""

import json
import math
from datetime import datetime, timezone

from constants import (
    ASYNC_LAUNCHED_STATUS, EVENT_FILE_PATTERN, FINISH_EVENT, ISO_UTC_FORMAT, MILLISECONDS_PER_SECOND, MIN_COUNT,
    STOP_EVENT, TOKEN_FIELDS,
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
    """Every `finish` and `stop` record (a dict) of one events file, read line by line; malformed lines are skipped."""

    with path.open(encoding="utf-8", errors="replace") as handle:
        for line in handle:
            try:
                record = json.loads(line)
            except (ValueError, RecursionError):
                continue

            if isinstance(record, dict) and record.get("event") in (FINISH_EVENT, STOP_EVENT):
                yield record


def add_tokens(tokens, raw):
    raw = raw if isinstance(raw, dict) else {}

    for name, key in TOKEN_FIELDS:
        tokens[name] += count(raw.get(key))


def file_events(path):
    """One events file as {"totals": {(project, slug): usage} of its synchronous finishes (`total` is filled in
    by the reader), "launches": [(agent_id, (project, slug), ts seconds)], "stops": {agent_id: (ts seconds, usage)}}."""

    events = {"totals": {}, "launches": [], "stops": {}}

    for record in event_records(path):
        if record["event"] == STOP_EVENT:
            if isinstance(record.get("agent_id"), str):
                events["stops"][record["agent_id"]] = (timestamp_seconds(record.get("ts")), record.get("usage"))

            continue

        project, slug = record.get("project"), record.get("slug")

        if not isinstance(project, str) or not isinstance(slug, str):
            continue

        usage = events["totals"].setdefault((project, slug), empty_usage())

        if record.get("status") == ASYNC_LAUNCHED_STATUS:
            if isinstance(record.get("agent_id"), str):
                events["launches"].append((record["agent_id"], (project, slug), timestamp_seconds(record.get("ts"))))

            continue

        usage["agentMilliseconds"] += count(record.get("duration_ms"))

        add_tokens(usage["tokens"], record.get("usage"))

    return events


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

        launches, stops = [], {}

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

            stops.update(fresh[key]["stops"])

        for agent_id, task, launched_at in launches:  # the stop may be in a later file than its launch
            stopped_at, raw = stops.get(agent_id, (None, None))

            if launched_at is None or stopped_at is None:
                continue

            usage = empty_usage()

            usage["agentMilliseconds"] = count((stopped_at - launched_at) * MILLISECONDS_PER_SECOND)

            add_tokens(usage["tokens"], raw)

            merge_usage(totals, task, usage)

        self._cache = fresh  # drops entries of changed or deleted files

        for usage in totals.values():
            tokens = usage["tokens"]

            tokens["total"] = sum(tokens[name] for name, _ in TOKEN_FIELDS)

        return totals
