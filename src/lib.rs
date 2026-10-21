mod aggregate;
mod backend;
mod sources;
mod transport;

use crate::backend::Backend;

#[cxx::bridge(namespace = "fiat")]
pub mod ffi {
    #[derive(Debug, Clone)]
    struct Rate {
        currency: String,
        value: f64,
        candle: u64,
    }

    #[derive(Debug, Clone)]
    struct Snapshot {
        revision: u64,
        rates: Vec<Rate>,
        error: String,
    }

    extern "Rust" {
        type Backend;
        fn backend(proxy: String, username: String, password: String) -> Box<Backend>;
        fn currencies() -> Vec<String>;
        fn is_ok(self: &Backend) -> bool;
        fn get_error(self: &Backend) -> String;
        fn run(self: &Backend);
        fn cancel(self: &Backend);
        fn snapshot(self: &Backend) -> Snapshot;
        #[cfg(feature = "test-transport")]
        fn test_backend(endpoint: String) -> Box<Backend>;
        #[cfg(feature = "test-clock")]
        fn test_advance_clock(self: &Backend, seconds: u64) -> bool;
        #[cfg(feature = "test-clock")]
        fn test_request_poll(self: &Backend);
    }
}

fn backend(proxy: String, username: String, password: String) -> Box<Backend> {
    Box::new(Backend::new(&proxy, &username, &password))
}

fn currencies() -> Vec<String> {
    sources::Currency::ALL
        .iter()
        .map(|currency| currency.code().to_owned())
        .collect()
}

#[cfg(feature = "test-transport")]
fn test_backend(endpoint: String) -> Box<Backend> {
    Box::new(Backend::test_new(endpoint))
}
