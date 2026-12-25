//! End-to-end tests: the real `crafthub` program, its shared server and the bridge AI clients
//! launch, against a stand-in engine. Each test has a hub folder and a home folder of its own in
//! a temporary folder, so the person's own settings and AI clients are never touched.
//!
//! This test program is also the stand-in engine: started with `CRAFTHUB_E2E_ENGINE` set, it is
//! an MCP engine instead (see `engine.rs`). So the engine is built with the tests and nothing
//! else, and no release build contains it. That is why the tests have their own small runner
//! (`harness = false`): the standard one owns `main`, and prints to stdout, which the engine
//! needs for MCP.
//!
//! `cargo test --test e2e` runs them; a name, or part of one, runs only those tests.

#![allow(clippy::disallowed_methods)]

mod access_cases;
mod app_cases;
mod bridge_cases;
mod claude;
mod client_cases;
#[path = "../common/mod.rs"]
mod common;
mod doctor_cases;
mod earlier_cases;
mod engine;
mod engine_cases;
mod install_cases;
mod lifetime_cases;
mod live_cases;
mod scenarios;
mod session_cases;
mod settings_cases;
mod support;
mod workspace_cases;

use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

fn main() -> ExitCode {
    if let Some((port, quiet)) = engine_cases::asked_to_serve() {
        return engine_cases::serve_with_updates(port, quiet);
    }
    if let Some(port) = earlier_cases::asked_to_serve() {
        return earlier_cases::serve(port);
    }
    if std::env::var_os(engine::SLEEP_VAR).is_some() {
        engine::sleep_forever();
    }
    if let Some(record) = std::env::var_os(engine::RECORD_VAR) {
        return engine::run(record.into());
    }
    let all: Vec<scenarios::Test> = [
        scenarios::ALL,
        live_cases::ALL,
        workspace_cases::ALL,
        lifetime_cases::ALL,
        settings_cases::ALL,
        app_cases::ALL,
        access_cases::ALL,
        client_cases::ALL,
        install_cases::ALL,
        session_cases::ALL,
        engine_cases::ALL,
        bridge_cases::ALL,
        doctor_cases::ALL,
        earlier_cases::ALL,
    ]
    .concat();
    let outcome = run_tests(&all);
    support::clean_up();
    outcome
}

/// Runs the tests that the command line picks, all at once (or as many as `--test-threads` says):
/// each has its own folders and ports, and spends most of its time waiting.
fn run_tests(all: &[scenarios::Test]) -> ExitCode {
    let (mut filters, mut skips) = (Vec::new(), Vec::new());
    let (mut exact, mut list, mut only_ignored) = (false, false, false);
    let mut at_once = usize::MAX;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--exact" => exact = true,
            "--list" => list = true,
            "--ignored" => only_ignored = true,
            "--skip" => skips.extend(args.next()),
            "--test-threads" => at_once = args.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0).unwrap_or(at_once),
            // The standard runner's other options that take a value; the rest don't matter here.
            "--format" | "--color" | "--logfile" | "-Z" => {
                args.next();
            }
            flag if flag.starts_with('-') => {}
            filter => filters.push(filter.to_string()),
        }
    }
    let matches = |name: &str, pattern: &String| if exact { name == pattern } else { name.contains(pattern.as_str()) };
    let chosen: Vec<&scenarios::Test> = all
        .iter()
        .filter(|(name, _)| !only_ignored && (filters.is_empty() || filters.iter().any(|f| matches(name, f))) && !skips.iter().any(|s| matches(name, s)))
        .collect();
    if list {
        for (name, _) in &chosen {
            println!("{name}: test");
        }
        return ExitCode::SUCCESS;
    }

    println!("\nrunning {} test{}", chosen.len(), if chosen.len() == 1 { "" } else { "s" });
    support::prepare();
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let (say, said) = mpsc::channel();
    let (mut failed, mut skipped) = (Vec::new(), 0);
    thread::scope(|scope| {
        for _ in 0..at_once.min(chosen.len()) {
            let (say, next, chosen) = (say.clone(), &next, &chosen);
            scope.spawn(move || {
                while let Some(&&(name, test)) = chosen.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let outcome = thread::Builder::new().name(name.to_string()).spawn(test).expect("a thread for the test").join();
                    let _ = say.send((name, outcome));
                }
            });
        }
        drop(say);
        for (name, outcome) in said {
            match outcome.map_err(|panic| panic.downcast::<support::Skipped>()) {
                Ok(()) => println!("test {name} ... ok"),
                Err(Ok(why)) => {
                    println!("test {name} ... ignored, {}", why.0);
                    skipped += 1;
                }
                Err(Err(_)) => {
                    println!("test {name} ... FAILED");
                    failed.push(name);
                }
            }
        }
    });
    let verdict = if failed.is_empty() { "ok" } else { "FAILED" };
    if !failed.is_empty() {
        println!("\nfailures:\n    {}", failed.join("\n    "));
    }
    println!(
        "\ntest result: {verdict}. {} passed; {} failed; {skipped} ignored; {} filtered out; finished in {:.2}s\n",
        chosen.len() - failed.len() - skipped,
        failed.len(),
        all.len() - chosen.len(),
        started.elapsed().as_secs_f64()
    );
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
