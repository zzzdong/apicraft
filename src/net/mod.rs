//! Async transport layer built on tokio, hyper and rustls, bridged into Rune's `Latest` pool.

use std::sync::OnceLock;

pub mod client;
pub mod tls;

/// Shared multi-thread tokio runtime. Worker count is kept small because Rune's own task pool
/// already supplies the threads that call `Runtime::block_on`.
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("apicraft-io")
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}
