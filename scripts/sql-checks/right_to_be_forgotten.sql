-- Deleting one profile row must remove everything that belongs to it and nothing else.
-- Every foreign key to profiles must cascade.
DO $$
DECLARE
    a BIGINT;
    b BIGINT;
    leftovers BIGINT;
    not_cascading TEXT;
BEGIN
    SELECT STRING_AGG(conrelid::regclass::TEXT, ', ')
    INTO not_cascading
    FROM pg_constraint
    WHERE contype = 'f'
      AND confrelid = 'profiles'::regclass
      AND confdeltype <> 'c';
    ASSERT not_cascading IS NULL, 'foreign keys to profiles without ON DELETE CASCADE: ' || COALESCE(not_cascading, '');

    INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at) VALUES ('github', '1', 'Alice', '2026-01-01 00:00+00', '2026-01-01 00:00+00') RETURNING id INTO a;
    INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at) VALUES ('gitlab', '1', 'bob', '2026-01-01 00:00+00', '2026-01-01 00:00+00') RETURNING id INTO b;

    INSERT INTO profile_view_counters (profile_id, total_views, windows_hour) VALUES (a, 5, '2026-01-01 10:00+00'), (b, 7, '2026-01-01 10:00+00');
    INSERT INTO profile_hourly_views (profile_id, hour, views) VALUES (a, '2026-01-01 10:00+00', 5), (b, '2026-01-01 10:00+00', 7);
    INSERT INTO profile_username_history (profile_id, provider, username_lower, first_seen_at, last_seen_at) VALUES (a, 'github', 'alice', '2026-01-01 00:00+00', '2026-01-01 00:00+00'), (b, 'gitlab', 'bob', '2026-01-01 00:00+00', '2026-01-01 00:00+00');
    INSERT INTO profile_referrals (referred_profile_id, referrer_profile_id) VALUES (b, a);
    INSERT INTO profile_readme_checks (profile_id, repo_state, counter_state, next_check_at) VALUES (a, 'exists', 'present', '2026-01-01 00:00+00'), (b, 'missing', 'absent', '2026-01-01 00:00+00');
    INSERT INTO admin_actions (admin_provider_user_id, action, profile_id, created_at) VALUES ('9', 'profile_delete', a, '2026-01-01 00:00+00'), ('9', 'profile_delete', b, '2026-01-01 00:00+00');
    INSERT INTO sessions (sid_hash, profile_id, created_at, expires_at) VALUES (DECODE(REPEAT('aa', 32), 'hex'), a, '2026-01-01 00:00+00', '2027-01-01 00:00+00'), (DECODE(REPEAT('bb', 32), 'hex'), b, '2026-01-01 00:00+00', '2027-01-01 00:00+00');

    DELETE FROM profiles WHERE id = a;

    SELECT (SELECT COUNT(*) FROM profile_view_counters WHERE profile_id = a)
         + (SELECT COUNT(*) FROM profile_hourly_views WHERE profile_id = a)
         + (SELECT COUNT(*) FROM profile_username_history WHERE profile_id = a)
         + (SELECT COUNT(*) FROM profile_referrals WHERE referrer_profile_id = a OR referred_profile_id = a)
         + (SELECT COUNT(*) FROM sessions WHERE profile_id = a)
         + (SELECT COUNT(*) FROM profile_readme_checks WHERE profile_id = a)
         + (SELECT COUNT(*) FROM admin_actions WHERE profile_id = a)
    INTO leftovers;
    ASSERT leftovers = 0, 'rows of the deleted profile are left behind';

    ASSERT (SELECT COUNT(*) FROM profile_view_counters WHERE profile_id = b) = 1, 'other profile lost its total';
    ASSERT (SELECT COUNT(*) FROM profile_hourly_views WHERE profile_id = b) = 1, 'other profile lost its hourly row';
    ASSERT (SELECT COUNT(*) FROM profile_username_history WHERE profile_id = b) = 1, 'other profile lost its history';
    ASSERT (SELECT COUNT(*) FROM sessions WHERE profile_id = b) = 1, 'other profile lost its session';
    ASSERT (SELECT COUNT(*) FROM profile_readme_checks WHERE profile_id = b) = 1, 'other profile lost its README check';
    ASSERT (SELECT COUNT(*) FROM admin_actions WHERE profile_id = b) = 1, 'other profile lost its admin journal';
END
$$;
