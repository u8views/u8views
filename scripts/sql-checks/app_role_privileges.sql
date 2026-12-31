-- The DML-only role (scripts/db/app_role.sql, applied by migrations-check.sh as u8views_app_check) can read and write data
-- and nothing else.
DO $$
DECLARE
    profile BIGINT;
    refused BOOLEAN;
BEGIN
    SET LOCAL ROLE u8views_app_check;

    INSERT INTO profiles (provider, provider_user_id, username, created_at, last_login_at) VALUES ('github', 'role-check', 'Role', '2026-01-01 00:00+00', '2026-01-01 00:00+00') RETURNING id INTO profile;
    INSERT INTO profile_view_counters (profile_id, windows_hour) VALUES (profile, '2026-01-01 10:00+00');
    INSERT INTO profile_hourly_views (profile_id, hour, views) VALUES (profile, '2026-01-01 10:00+00', 1);
    UPDATE profile_view_counters SET total_views = total_views + 1 WHERE profile_id = profile;
    ASSERT (SELECT COUNT(*) FROM profile_hourly_views WHERE profile_id = profile) = 1, 'the app role must read what it wrote';

    refused := FALSE;
    BEGIN
        TRUNCATE profile_hourly_views;
    EXCEPTION WHEN insufficient_privilege THEN refused := TRUE;
    END;
    ASSERT refused, 'the app role must not TRUNCATE';

    refused := FALSE;
    BEGIN
        EXECUTE 'DROP TABLE profile_hourly_views';
    EXCEPTION WHEN insufficient_privilege THEN refused := TRUE;
    END;
    ASSERT refused, 'the app role must not DROP';

    refused := FALSE;
    BEGIN
        EXECUTE 'ALTER TABLE profiles ADD COLUMN extra INT NULL';
    EXCEPTION WHEN insufficient_privilege THEN refused := TRUE;
    END;
    ASSERT refused, 'the app role must not ALTER';

    refused := FALSE;
    BEGIN
        EXECUTE 'CREATE TABLE app_role_must_not_create (id INT NULL)';
    EXCEPTION WHEN insufficient_privilege THEN refused := TRUE;
    END;
    ASSERT refused, 'the app role must not CREATE tables';

    -- the journal of the admin is append-only
    INSERT INTO admin_actions (admin_provider_user_id, action, profile_id, created_at) VALUES ('9', 'profile_delete', profile, '2026-01-01 00:00+00');
    refused := FALSE;
    BEGIN
        UPDATE admin_actions SET action = 'nothing' WHERE profile_id = profile;
    EXCEPTION WHEN insufficient_privilege THEN refused := TRUE;
    END;
    ASSERT refused, 'the app role must not UPDATE the journal of the admin';

    refused := FALSE;
    BEGIN
        DELETE FROM admin_actions WHERE profile_id = profile;
    EXCEPTION WHEN insufficient_privilege THEN refused := TRUE;
    END;
    ASSERT refused, 'the app role must not DELETE from the journal of the admin';

    -- deleting a profile (right to be forgotten) is data manipulation: it must work
    DELETE FROM profiles WHERE id = profile;
    ASSERT (SELECT COUNT(*) FROM profile_hourly_views WHERE profile_id = profile) = 0, 'the cascade must work for the app role';
    ASSERT (SELECT COUNT(*) FROM admin_actions WHERE profile_id = profile) = 0, 'the cascade must reach the journal of the admin';
END
$$;
