use std::time::Instant;

use agent_dash_core::Monitor;

fn main() {
    let mut monitor = Monitor::default();
    for round in 0..2 {
        let started = Instant::now();
        let snapshot = monitor.snapshot();
        eprintln!("round {round}: {} sessions in {:?}", snapshot.sessions.len(), started.elapsed());
        if round == 1 {
            println!("{}", serde_json::to_string_pretty(&snapshot).unwrap_or_default());
        }
    }
}
