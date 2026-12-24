use crate::ErrorKind;
use crate::state::DirectoryInfo;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions,
};
use sqlx::{Pool, Sqlite};
use fs4::tokio::AsyncFileExt as _;
use std::path::Path;
use std::time::Duration;

pub(crate) async fn connect(
    app_identifier: &str,
) -> crate::Result<Pool<Sqlite>> {
    let settings_dir = DirectoryInfo::initial_settings_dir_path(app_identifier)
        .ok_or(ErrorKind::FSError(
            "could not find valid config dir".to_string(),
        ))?;

    crate::util::io::create_dir_all(&settings_dir).await?;

    let db_path = settings_dir.join("app.db");

    connect_app_db(&db_path).await
}

/// Moves the application directory of a previous app identifier to the current one, and
/// rewrites the absolute paths the database stores into it. Does nothing when a custom
/// `THESEUS_CONFIG_DIR` is set, when there is no previous directory, or when the current one
/// already exists.
pub async fn adopt_previous_app_directory(
    previous: &str,
    app_identifier: &str,
) -> crate::Result<()> {
    if std::env::var_os("THESEUS_CONFIG_DIR").is_some() {
        return Ok(());
    }
    let Some(data_dir) = dirs::data_dir() else {
        return Ok(());
    };
    let (old_dir, new_dir) =
        (data_dir.join(previous), data_dir.join(app_identifier));
    if !old_dir.is_dir() || new_dir.exists() {
        return Ok(());
    }

    let lock = tokio::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(old_dir.join("store.lock"))
        .await?;
    if let Err(fs4::TryLockError::WouldBlock) = lock.try_lock() {
        return Err(ErrorKind::FSError(format!(
            "{} is still in use. Close the other launcher and start again.",
            old_dir.display()
        ))
        .into());
    }
    tracing::info!("Moving {} to {}", old_dir.display(), new_dir.display());
    let db_path = old_dir.join("app.db");
    let (from, to) =
        (old_dir.display().to_string(), new_dir.display().to_string());
    let has_db = db_path.exists();
    if has_db {
        rewrite_paths(&db_path, &from, &to).await?;
    }
    drop(lock);
    if let Err(error) = tokio::fs::rename(&old_dir, &new_dir).await {
        if has_db {
            rewrite_paths(&db_path, &to, &from).await?;
        }
        return Err(error.into());
    }
    Ok(())
}

/// Replaces the directory `from` with `to` in every text column: the directory itself (such
/// as `custom_dir`), paths inside it, and either inside JSON strings.
async fn rewrite_paths(db_path: &Path, from: &str, to: &str) -> crate::Result<()> {
    let pool = open_app_db_pool(db_path).await?;
    let sep = std::path::MAIN_SEPARATOR.to_string();
    let tables: Vec<(String,)> = sqlx::query_as(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx%'",
    )
    .fetch_all(&pool)
    .await?;
    for (table,) in tables {
        let columns: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM pragma_table_info(?1) WHERE upper(type) LIKE '%TEXT%'",
        )
        .bind(&table)
        .fetch_all(&pool)
        .await?;
        for (column,) in columns {
            // Table and column names come from the schema itself.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE \"{table}\" SET \"{column}\" = CASE WHEN \"{column}\" = ?1 THEN ?2 \
                 ELSE replace(replace(\"{column}\", ?1 || ?3, ?2 || ?3), ?1 || '\"', ?2 || '\"') END \
                 WHERE instr(\"{column}\", ?1) > 0"
            )))
            .bind(from)
            .bind(to)
            .bind(&sep)
            .execute(&pool)
            .await?;
        }
    }
    pool.close().await;
    Ok(())
}

async fn connect_app_db(db_path: &Path) -> crate::Result<Pool<Sqlite>> {
    if let Err(err) =
        super::db_backup::maybe_backup_existing_app_db(db_path).await
    {
        tracing::warn!(
            "Continuing without a pre-migration app database backup: {err}"
        );
    }
    open_migrated_app_db(db_path).await
}

async fn open_migrated_app_db(db_path: &Path) -> crate::Result<Pool<Sqlite>> {
    let pool = open_app_db_pool(db_path).await?;

    if let Err(err) = stale_data_cleanup(&pool).await {
        tracing::warn!(
            "Failed to clean up stale data from state database before migrations: {err}"
        );
    }

    sqlx::migrate!().run(&pool).await?;
    record_current_app_version(&pool).await?;

    if let Err(err) = stale_data_cleanup(&pool).await {
        tracing::warn!(
            "Failed to clean up stale data from state database: {err}"
        );
    }

    Ok(pool)
}

async fn open_app_db_pool(db_path: &Path) -> crate::Result<Pool<Sqlite>> {
    let conn_options = SqliteConnectOptions::new()
        .filename(db_path)
        .busy_timeout(Duration::from_secs(30))
        .journal_mode(SqliteJournalMode::Wal)
        .optimize_on_close(true, None)
        .create_if_missing(true);

    Ok(SqlitePoolOptions::new()
        .max_connections(10)
        .min_connections(1)
        .idle_timeout(Duration::from_secs(120))
        .connect_with(conn_options)
        .await?)
}

async fn record_current_app_version(pool: &Pool<Sqlite>) -> crate::Result<()> {
    let previous_version = sqlx::query_scalar!(
        "SELECT value FROM app_metadata WHERE key = 'app_version'"
    )
    .fetch_optional(pool)
    .await?;
    let already_used_sync_update = previous_version
        .as_deref()
        .and_then(|version| {
            let mut parts = version.split('.');
            Some((
                parts.next()?.parse::<u64>().ok()?,
                parts.next()?.parse::<u64>().ok()?,
            ))
        })
        .is_some_and(|version| version >= (0, 20));

    if env!("CARGO_PKG_VERSION").starts_with("0.20.")
        && already_used_sync_update
    {
        let mut settings = super::Settings::get(pool).await?;
        if settings.pending_update_toast_for_version.is_some() {
            settings.pending_update_toast_for_version = None;
            settings.update(pool).await?;
        }
    }

    sqlx::query!(
        "
		INSERT INTO app_metadata (key, value, updated_at)
		VALUES ('app_version', ?, unixepoch())
		ON CONFLICT(key) DO UPDATE SET
			value = excluded.value,
			updated_at = excluded.updated_at
		",
        env!("CARGO_PKG_VERSION"),
    )
    .execute(pool)
    .await?;

    Ok(())
}

/// Cleans up data from the database that is no longer referenced, but must be
/// kept around for a little while to allow users to recover from accidental
/// deletions.
async fn stale_data_cleanup(pool: &Pool<Sqlite>) -> crate::Result<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let has_skin_tables = sqlx::query!(
		"SELECT COUNT(*) AS \"count!: i64\" FROM sqlite_master WHERE type = 'table' AND name IN ('custom_minecraft_skins', 'minecraft_users')",
	)
	.fetch_one(&mut *tx)
	.await?
	.count == 2;

    if has_skin_tables {
        sqlx::query!(
			"DELETE FROM custom_minecraft_skins WHERE minecraft_user_uuid NOT IN (SELECT uuid FROM minecraft_users)"
		)
		.execute(&mut *tx)
		.await?;
    }

    tx.commit().await?;

    Ok(())
}
