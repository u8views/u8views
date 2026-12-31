# ADR 0002. Window counters in `profile_view_counters` and a plain primary key of the hourly table

Status: **accepted** (2026-12-03). It replaced ADR 0001, which is not in this repository; what remains of it is in "What came before".
The benchmark scripts are not here either.

## Decision

1. `profile_hourly_views`: a **plain** `PRIMARY KEY (profile_id, hour)` without `INCLUDE`, `fillfactor = 80`.
2. **`profile_view_counters`**: `total_views` and a cache of the sliding windows, `hour_views`, `day_views`, `week_views`, `month_views`, with
   `windows_hour` (the hour they were computed for), `fillfactor = 70`.
3. A view in the hour `windows_hour` only increments the counters. The first view of a new hour computes the windows with one `SUM` over the
   hourly table (once per profile and hour) and sets `windows_hour`. The hourly table is updated on every view.

The windows slide from the start of the current hour (UTC): 24 hours, 7 days, a calendar month (`docs/decisions.md`, "Counting views"). They
change only when the hour does.

## What came before

ADR 0001 compared ways to store the views per hour on 1 CPU and 1 GB of memory, with 80 million rows (10 000 profiles, every hour of a year):

| | Table | Read of the windows, p50 | View and read, p50 / tps | Erasing a profile |
|---|---|---|---|---|
| plain primary key | 7.2 GB | 22.9 ms | 64 ms / 98 | 329 ms |
| primary key with `INCLUDE (views)` | 9.6 GB | 0.77 ms | 4.1 ms / 456 | 349 ms |
| monthly partitions | 7.2 GB | 9.6 ms | 92 ms / 98 | 323 ms |
| TimescaleDB, compressed | 0.7 GB | 3.1 ms | 93 ms / 119 | 89 ms |

The bottleneck was random reads: the rows of one profile are scattered over a table that does not fit into memory. The covering index won, and
neither partitions nor TimescaleDB were worth an extension or the upkeep. TimescaleDB is worth another look when the disk becomes the limit (a table
above 20 to 30 GB: it was 13 times smaller) or when old hours have to be dropped in bulk.

## Why

The same load on both (900 profiles, 12 dense months, 30 s for an "hour", 8 clients, default autovacuum, 1 CPU). A request is a view and
a read of hour, day, week and month:

| | Before: `INCLUDE`, no counters | Now |
|---|---|---|
| tps, 15 minutes, no memory limit | 638 | **1357** |
| index, MB | 501.6 → 502.3 | 289.8 → 292.0 |
| table, MB | 361 → 377 | 454 → 457 |
| HOT updates | 0% | **99.9%** |
| dead tuples | 547 thousand, growing | 12 thousand, stable |
| visibility map | 100% → 95.9% | 99.3% |

With 1 GB and 1 CPU for 60 minutes (120 simulated hours): 1221 tps, no failures, index 289.8 → 296.8 MB, table 454.0 → 467.3 MB, 99.6% HOT,
autovacuum was not needed.

- With `INCLUDE (views)` no update of the current hour was a HOT one: dead tuples and the table grew and the visibility map degraded.
- The counters take the heavy `SUM … FILTER` off the hot path, and the covering index that made it fast is not needed any more (the heavy
  query runs once per profile and hour, about 2 to 5 ms).
- The counters were compared with a `SUM` over the hourly table for all 900 profiles.

## Consequences and limits

- **Writing has two paths.** A view in the cached hour is one statement (CTE): the `UPDATE` of the counters `WHERE windows_hour = $hour`, which
  also locks the row, and the `INSERT … ON CONFLICT` into the hourly table from its result. The first view of a new hour is a transaction:
  `FOR UPDATE` of the counters with the `INSERT … ON CONFLICT`, then a separate `UPDATE` that computes the windows. It is separate on purpose: in
  one statement the `SUM` would read a snapshot from before the wait for the lock and miss the hours committed meanwhile.
- **The history on the home page and the profile page warm the cache** (`profile::recent_with_views`, `views::counts_warming_cache`): they lock the
  rows with an old `windows_hour` (`FOR NO KEY UPDATE … SKIP LOCKED`, the condition is checked again under the lock), compute the windows with one
  `SUM` per profile and store them with `windows_hour`. No parallel view is lost, because whoever changes the windows of the current hour sets
  `windows_hour` in the same transaction. `SKIP LOCKED` does not wait, so two lists cannot deadlock. At most one write per profile and hour.
  The badges and `count.json` (`views::counts`) write nothing.
- The list of 32 out of 3000 profiles: 0.13 ms when the rows are fresh, 9 ms once an hour when they are not (1 CPU, `pgbench`).
- `windows_hour` is `NOT NULL` without a default: the application sets it when it creates the row, together with the profile.
- A correction of the hourly table from outside reaches the counters at the next hour.
- The hourly table is about 20% larger because of the `fillfactor`.
- A slow read without the counters (admin, charts) is slower without `INCLUDE`: 23 against 0.8 ms in the dense case.
- Not measured: months of real data, 10 000 profiles, the load on the locks, `UNLOGGED` counters, `fillfactor` 90, batched increments, folding
  old hours into days.
