//! The upload service without any window, for `tools/upload-test.mjs`.
//!
//! `headless <data folder> <watched folder>` with `PICTRAY_TEST_SERVER` and `PICTRAY_TEST_KEY` set.
//! Prints the status as one JSON line whenever it changes. Commands on stdin: `pause`, `resume`, `now`.
//! The key only lives in memory here, the app itself uses the Windows Credential Manager.

use pictray::engine::{Config, Engine, KeyStore};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

struct Memory(Mutex<Option<String>>);

impl KeyStore for Memory {
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn set(&self, key: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(key.into());
        Ok(())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let var = |name| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let key = var("PICTRAY_TEST_KEY");
    let store = Memory(Mutex::new(Some(key.clone())));
    let mut config = Config::new(args[1].clone().into(), Box::new(store));
    if let Ok(s) = std::env::var("PICTRAY_TEST_TRUNCATED_SECS") {
        config.quiet.truncated = Duration::from_secs(s.parse().expect("seconds"));
    }

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let engine = Engine::start(config, runtime.handle()).unwrap();
    if !engine.is_set_up() {
        engine
            .set_account(&var("PICTRAY_TEST_SERVER"), Some(&key), false)
            .unwrap();
        engine.add_folder(Path::new(&args[2])).unwrap();
    }

    let commands = engine.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match line.trim() {
                "pause" => commands.set_paused(true),
                "resume" => commands.set_paused(false),
                "now" => commands.try_now(),
                _ => {}
            }
        }
    });

    runtime.block_on(async {
        let mut changes = engine.subscribe();
        loop {
            let line = serde_json::json!({
                "snapshot": engine.snapshot(),
                "problems": engine.problems(),
            });
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                return;
            }
            drop(out);
            tokio::time::sleep(Duration::from_millis(50)).await;
            // Some parts are only renewed once per second, so look again even without a change.
            let _ = tokio::time::timeout(Duration::from_secs(1), changes.changed()).await;
        }
    });
}
