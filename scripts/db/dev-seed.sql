-- Local demo data for looking at the pages and charts (just db-seed). Development only: it deletes and recreates the profile
-- `octocat` (GitHub user 583231) and the profiles named `demo-*`; nothing else is touched. Safe to run again (it moves the dates
-- to today). It takes a while (a minute or more): 1024 x 1024 demo profiles and a couple of million rows of hourly views.
--
-- A year of history, shaped like a young service:
--   * profiles: 1024 x 1024 `demo-N` profiles join over the last 365 days, the number per day grows towards today (N is the
--     order of joining);
--   * views: every 256th profile has an hourly series (a few a lot and most a little, a long tail, more in the daytime and less
--     at the weekend); the other profiles have only a total (three quarters of them are seen); octocat has a view in most hours;
--   * referrals: about a third of the profiles came through a friend (octocat or an earlier demo profile);
--   * README checks: most badges are present, the others absent, removed, no repository or not checked yet;
--   * three profiles are hidden by "forget me" (they are counted until erased).
-- With this data /github/octocat is a real profile (the empty fixture is used only when there is no such row), /stats has every
-- block filled, the views chart has an hourly series, the referral chart has bars.
-- Scripts are exempt from the "no NOW()" rule of the migrations.

BEGIN;

DELETE FROM profiles WHERE (provider = 'github' AND provider_user_id = '583231') OR username LIKE 'demo-%';

INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at)
VALUES ('github', '583231', 'octocat', NOW() - INTERVAL '400 days', NOW());

-- registrations: the number joining per day grows towards today (a young service); the id order is the order of joining, so
-- `demo-N` has the id (first demo id + N - 1): the referrals below rely on it
INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at)
SELECT 'github',
       'demo-' || g.n,
       'demo-' || g.n,
       NOW() - INTERVAL '365 days' * (1 - SQRT(g.n::DOUBLE PRECISION / 1048576)),
       NOW()
FROM GENERATE_SERIES(1, 1048576) AS g (n)
ORDER BY g.n;

-- referrals: about every third demo profile came through a friend: half of them through octocat, the others through an earlier
-- demo profile (chosen by hash among those who joined before)
INSERT INTO profile_referrals (referred_profile_id, referrer_profile_id)
SELECT d.id,
       CASE WHEN ABS(HASHTEXT('by-' || d.username)) % 2 = 0
                THEN o.id
            ELSE b.base + 1 + ABS(HASHTEXT('friend-' || d.username)) % (d.id - b.base - 1)
           END
FROM profiles AS d
         CROSS JOIN (SELECT MIN(r.id) - 1 AS base FROM profiles AS r WHERE r.username LIKE 'demo-%') AS b
         INNER JOIN profiles AS o ON o.provider = 'github' AND o.provider_user_id = '583231'
WHERE d.username LIKE 'demo-%'
  AND ABS(HASHTEXT(d.username)) % 3 = 0
  AND (ABS(HASHTEXT('by-' || d.username)) % 2 = 0 OR d.id - b.base > 1);

-- views of octocat: an hourly series for the last 365 days, busier in the daytime and on some days
INSERT INTO profile_hourly_views (profile_id, hour, views)
SELECT o.id, h.hour, h.views
FROM profiles AS o
         CROSS JOIN LATERAL (
    SELECT g.hour AS hour,
           (ABS(HASHTEXT('views-' || g.hour::TEXT)) % 4)
               * (1 + ABS(HASHTEXT('day-' || DATE_TRUNC('day', g.hour)::TEXT)) % 6)
               * (CASE WHEN EXTRACT(HOUR FROM g.hour) BETWEEN 8 AND 20 THEN 2 ELSE 1 END) AS views
    FROM GENERATE_SERIES(DATE_TRUNC('hour', NOW()) - INTERVAL '365 days', DATE_TRUNC('hour', NOW()), INTERVAL '1 hour') AS g (hour)
    ) AS h
WHERE o.provider = 'github' AND o.provider_user_id = '583231'
  AND h.views > 0;

-- views of the demo profiles with a series (every 256th), from the day they joined. The weight (1..100) gives the long tail;
-- it sets how likely an hour is to have a view and how many views it has. The daytime (UTC 8-20) is busier, the weekend quieter.
INSERT INTO profile_hourly_views (profile_id, hour, views)
SELECT p.id, h.hour, 1 + ABS(HASHTEXT('v-' || p.username || h.hour::TEXT)) % (1 + w.weight / 2)
FROM profiles AS p
         CROSS JOIN LATERAL (SELECT 1 + (ABS(HASHTEXT('weight-' || p.username)) % 1000) * (ABS(HASHTEXT('weight-' || p.username)) % 1000) / 10000 AS weight) AS w
         CROSS JOIN LATERAL (SELECT g.hour AS hour
                             FROM GENERATE_SERIES(DATE_TRUNC('hour', p.created_at),
                                                  DATE_TRUNC('hour', NOW()),
                                                  INTERVAL '1 hour') AS g (hour)) AS h
WHERE p.username LIKE 'demo-%'
  AND ABS(HASHTEXT('series-' || p.username)) % 256 = 0
  AND ABS(HASHTEXT('hour-' || p.username || h.hour::TEXT)) % 1000
      < LEAST(800, 5 + w.weight * 6)
          * (CASE WHEN EXTRACT(HOUR FROM h.hour) BETWEEN 8 AND 20 THEN 100 ELSE 45 END)
          * (CASE WHEN EXTRACT(ISODOW FROM h.hour) >= 6 THEN 60 ELSE 100 END) / 10000;

-- the counters follow from the series (octocat has 12000 more from before the series); the demo profiles without a series have
-- only a total: three quarters of them are seen, with a long tail
INSERT INTO profile_view_counters (profile_id, total_views, windows_hour, hour_views, day_views, week_views, month_views)
SELECT p.id,
       CASE WHEN COUNT(v.hour) > 0 OR p.username = 'octocat' THEN COALESCE(SUM(v.views), 0) + CASE WHEN p.username = 'octocat' THEN 12000 ELSE 0 END
            WHEN ABS(HASHTEXT('active-' || p.username)) % 4 <> 0
                THEN 1 + (ABS(HASHTEXT('total-' || p.username)) % 1000) * (ABS(HASHTEXT('total-' || p.username)) % 1000) / 2000
            ELSE 0 END,
       DATE_TRUNC('hour', NOW()),
       COALESCE(SUM(v.views) FILTER (WHERE v.hour = DATE_TRUNC('hour', NOW())), 0),
       COALESCE(SUM(v.views) FILTER (WHERE v.hour >= DATE_TRUNC('hour', NOW()) - INTERVAL '1 day'), 0),
       COALESCE(SUM(v.views) FILTER (WHERE v.hour >= DATE_TRUNC('hour', NOW()) - INTERVAL '7 days'), 0),
       COALESCE(SUM(v.views) FILTER (WHERE v.hour >= DATE_TRUNC('hour', NOW()) - INTERVAL '1 month'), 0)
FROM profiles AS p
         LEFT JOIN profile_hourly_views AS v ON v.profile_id = p.id
WHERE p.username LIKE 'demo-%' OR (p.provider = 'github' AND p.provider_user_id = '583231')
GROUP BY p.id, p.username;

-- what the README worker found (six in ten badges are present; the rest: absent, removed, no repository, not checked yet). The next check is far away, so a running worker does not replace the demo states with answers
-- about users that do not exist.
INSERT INTO profile_readme_checks (profile_id, repo_state, counter_state, first_seen_at, last_seen_at, checked_at, next_check_at)
SELECT s.id,
       CASE WHEN s.kind = 8 THEN 'missing' WHEN s.kind = 9 THEN 'unknown' ELSE 'exists' END::PROFILE_REPO_STATE,
       CASE WHEN s.kind <= 5 THEN 'present'
            WHEN s.kind = 6 THEN 'absent'
            WHEN s.kind = 7 THEN 'removed'
            WHEN s.kind = 8 THEN 'absent'
            ELSE 'unknown' END::README_COUNTER_STATE,
       CASE WHEN s.kind <= 5 OR s.kind = 7 THEN s.created_at + INTERVAL '2 hours' END,
       CASE WHEN s.kind <= 5 THEN DATE_TRUNC('hour', NOW()) WHEN s.kind = 7 THEN s.created_at + INTERVAL '30 days' END,
       CASE WHEN s.kind <> 9 THEN DATE_TRUNC('hour', NOW()) END,
       NOW() + INTERVAL '10 years'
FROM (SELECT p.id AS id,
             p.created_at AS created_at,
             CASE WHEN p.username = 'octocat' THEN 1 ELSE ABS(HASHTEXT('readme-' || p.username)) % 10 END AS kind
      FROM profiles AS p
      WHERE p.username LIKE 'demo-%' OR (p.provider = 'github' AND p.provider_user_id = '583231')) AS s;

-- three profiles asked to be forgotten two days ago: hidden, but still in the numbers until they are erased
UPDATE profiles
SET deletion_requested_at = NOW() - INTERVAL '2 days'
WHERE id IN (SELECT p.id FROM profiles AS p WHERE p.username LIKE 'demo-%' ORDER BY HASHTEXT(p.username) LIMIT 3);

COMMIT;

-- a bulk load leaves no planner statistics, no visibility map and unset hint bits: the first reads of /stats (it scans the
-- whole hourly table) would pay for all of that, so pay it here, outside the transaction
VACUUM (ANALYZE) profiles, profile_referrals, profile_hourly_views, profile_view_counters, profile_readme_checks;
