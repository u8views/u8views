use sqlx::Type;

/// Git hosting services; mirrors the `GIT_PROVIDER` enum of the schema (migrations/20261202000000_init.sql).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Type)]
#[sqlx(type_name = "git_provider", rename_all = "snake_case")]
pub enum GitProvider {
    Github,
    Gitlab,
    Codeberg,
    GiteaCom,
    Bitbucket,
    Sourcehut,
    Gitee,
}
