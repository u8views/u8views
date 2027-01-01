-- The role the services connect with: data manipulation only (SELECT, INSERT, UPDATE, DELETE). The owner of the schema can
-- DROP, TRUNCATE and ALTER; a compromised service must not inherit that. The owner runs the migrations (`just migrate-up`).
--
-- Idempotent; run by the owner after the migrations (`just db-app-role`):
--   psql -v ON_ERROR_STOP=1 -v app_role=u8views_app -v app_password=... -f scripts/db/app_role.sql
-- Tables and sequences created by later migrations are granted automatically (default privileges below, valid for objects
-- created by the role that runs this script, i.e. the owner).

SELECT FORMAT('CREATE ROLE %I LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE', :'app_role')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles AS r WHERE r.rolname = :'app_role')
\gexec

SELECT FORMAT('ALTER ROLE %I PASSWORD %L', :'app_role', :'app_password')
\gexec

SELECT FORMAT('GRANT CONNECT ON DATABASE %I TO %I', CURRENT_DATABASE(), :'app_role')
\gexec

GRANT USAGE ON SCHEMA public TO :"app_role";
-- The journal of the admin is append-only for the services. The two statements are one transaction because this script runs again after
-- every `just migrate-up`: the first one gives the privileges back. Erasing a profile still removes its lines: a cascade runs with the
-- rights of the owner of the table.
BEGIN;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO :"app_role";
SELECT FORMAT('REVOKE UPDATE, DELETE ON TABLE admin_actions FROM %I', :'app_role')
WHERE TO_REGCLASS('public.admin_actions') IS NOT NULL
\gexec
COMMIT;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO :"app_role";
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO :"app_role";
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO :"app_role";

-- the migration bookkeeping is the owner's business
SELECT FORMAT('REVOKE ALL ON TABLE _sqlx_migrations FROM %I', :'app_role')
WHERE TO_REGCLASS('public._sqlx_migrations') IS NOT NULL
\gexec
