//! APICraft: a Postman/Hoppscotch-style HTTP client built on Rune, anomaly-rune-ui, tokio and hyper.

#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod codegen;
mod curl;
mod net;
mod openapi;
mod postman;
mod runner;
mod state;
mod store;
#[cfg(test)]
mod tests;
mod ui;
mod util;

fn main() {
    app::run();
}
