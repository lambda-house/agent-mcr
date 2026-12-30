//! Synchronous facade for the SQLite worker, called only on blocking threads.
use sqlx::{sqlite::SqliteConnectOptions, Column, Connection, Row, SqlSafeStr, SqliteConnection};
use std::{path::Path, sync::OnceLock, time::Duration};
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("SQLite runtime")
    })
}
pub struct Database {
    connection: Option<SqliteConnection>,
    // Catch even a best-effort flush that ignores SQLITE_BUSY.
    #[cfg(test)]
    pub(crate) expect_reads_only: bool,
}
impl Drop for Database {
    fn drop(&mut self) {
        if let Some(conn) = self.connection.take() {
            if tokio::runtime::Handle::try_current().is_err() {
                let _ = runtime().block_on(conn.close());
            }
        }
    }
}
impl Database {
    fn conn(&mut self) -> &mut SqliteConnection {
        self.connection.as_mut().expect("database connection")
    }
    pub fn open(path: &Path, readonly: bool, immutable: bool) -> Result<Self, String> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(!readonly)
            .read_only(readonly)
            .immutable(immutable)
            .busy_timeout(Duration::from_secs(3));
        runtime()
            .block_on(SqliteConnection::connect_with(&options))
            .map(|connection| Self {
                connection: Some(connection),
                #[cfg(test)]
                expect_reads_only: false,
            })
            .map_err(|e| e.to_string())
    }
    pub fn batch(&mut self, sql: impl SqlSafeStr) -> Result<(), String> {
        #[cfg(test)]
        assert!(!self.expect_reads_only, "unexpected database write during event read");
        runtime()
            .block_on(sqlx::raw_sql(sql).execute(self.conn()))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    pub fn execute(&mut self, sql: impl SqlSafeStr, args: &[&str]) -> Result<(), String> {
        #[cfg(test)]
        assert!(!self.expect_reads_only, "unexpected database write during event read");
        let mut q = sqlx::query(sql);
        for arg in args {
            q = q.bind(*arg);
        }
        runtime()
            .block_on(q.execute(self.conn()))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    pub fn rows(&mut self, sql: impl SqlSafeStr, args: &[&str]) -> Result<Vec<Vec<String>>, String> {
        let mut q = sqlx::query(sql);
        for arg in args {
            q = q.bind(*arg);
        }
        runtime()
            .block_on(q.fetch_all(self.conn()))
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|row| {
                row.columns()
                    .iter()
                    .map(|c| {
                        row.try_get::<String, _>(c.ordinal())
                            .or_else(|_| row.try_get::<i64, _>(c.ordinal()).map(|v| v.to_string()))
                            .map_err(|e| e.to_string())
                    })
                    .collect()
            })
            .collect()
    }
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        self.batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(value) => {
                if let Err(e) = self.batch("COMMIT") {
                    let _ = self.batch("ROLLBACK");
                    return Err(e);
                }
                Ok(value)
            }
            Err(e) => {
                let _ = self.batch("ROLLBACK");
                Err(e)
            }
        }
    }
}
