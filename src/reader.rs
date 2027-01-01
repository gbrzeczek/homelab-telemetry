//! Read connections, so that a slow query never holds up new data.

use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex},
};

use anyhow::Result;
use rusqlite::Connection;

#[derive(Clone)]
pub struct Reader(Arc<(Mutex<Vec<Connection>>, Condvar)>);

impl Reader {
    pub fn open(path: &Path) -> Result<Self> {
        let pool = (0..3).map(|_| crate::schema::open_read(path)).collect::<Result<_>>()?;
        Ok(Self(Arc::new((Mutex::new(pool), Condvar::new()))))
    }

    /// Runs a query on a free connection. Blocks, so not for async code.
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let (pool, free) = &*self.0;
        let mut guard = pool.lock().unwrap();
        let db = loop {
            match guard.pop() {
                Some(db) => break db,
                None => guard = free.wait(guard).unwrap(),
            }
        };
        drop(guard);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&db)));
        pool.lock().unwrap().push(db);
        free.notify_one();
        result.unwrap_or_else(|_| Err(anyhow::anyhow!("the query failed")))
    }

    pub async fn run<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> Result<T> + Send + 'static) -> Result<T> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.with(f)).await?
    }
}
