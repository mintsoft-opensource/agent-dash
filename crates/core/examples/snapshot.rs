//! Checks the readers against the real data of this machine.
//!
//! `cargo run -p agent-dash-core --example snapshot` prints numbers only: which agent CLIs were found, how many
//! sessions run, their token totals, and how many ended sessions and skills each tool has. Nothing a session said.
//! `-- --usage` also indexes the usage of the tools other than Claude Code (into a temp file that is deleted again).
//! `-- --verify` checks every reader against one session file of its tool and prints one line each: counts and fixed
//! words, nothing that names a person, a project or a session, so the output can be posted in an issue.
//! `-- --json` prints the whole snapshot instead, prompts and titles included.

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use agent_dash_core::recent::Recent;
use agent_dash_core::usage::{Grouping, Query, UsageIndex, local_time};
use agent_dash_core::{Monitor, config_dir, providers, verify};

fn main() {
    let flag = |name: &str| std::env::args().any(|arg| arg == name);
    if flag("--verify") {
        verify_providers();
        return;
    }
    let mut monitor = Monitor::default();
    let mut snapshot = monitor.snapshot();
    for round in 0..2 {
        let started = Instant::now();
        snapshot = monitor.snapshot();
        eprintln!("round {round}: {} sessions in {:?}", snapshot.sessions.len(), started.elapsed());
    }
    if flag("--json") {
        println!("{}", serde_json::to_string_pretty(&snapshot).unwrap_or_default());
        return;
    }
    println!("agents");
    for provider in &snapshot.providers {
        println!(
            "  {:<9} found={:<5} enabled={:<5} running={}",
            provider.id, provider.found, provider.enabled, provider.sessions
        );
    }
    println!("running sessions");
    for session in &snapshot.sessions {
        let usage = &session.usage;
        println!(
            "  {:<8} {:<8} {}{} model={} in={} out={} cache_read={} cache_write={} cost={} context={}/{} prompts={} tools={} errors={} pid={} transcript={}",
            session.agent,
            session.session_id.chars().take(8).collect::<String>(),
            session.status,
            if session.status_inferred { "(inferred)" } else { "" },
            session.model.as_deref().unwrap_or("-"),
            usage.input,
            usage.output,
            usage.cache_read,
            usage.cache_write_5m + usage.cache_write_1h,
            session.cost.map_or("-".to_string(), |cost| format!("{cost:.2}")),
            session.context_tokens.map_or("-".to_string(), |tokens| tokens.to_string()),
            session.context_window,
            session.prompts,
            session.tools,
            session.tool_errors,
            session.pid.map_or("-".to_string(), |pid| pid.to_string()),
            session.transcript,
        );
    }

    let started = Instant::now();
    let mut recent = Recent::with_providers(providers::others());
    let rows = recent.list_all(config_dir().as_deref(), &monitor.session_keys(), &HashSet::new(), "", 500);
    let mut ended: BTreeMap<&str, (usize, u32, usize)> = BTreeMap::new();
    for row in &rows {
        let entry = ended.entry(row.agent.as_str()).or_default();
        entry.0 += 1;
        entry.1 += row.prompts;
        entry.2 += usize::from(row.title.is_some());
    }
    println!("ended sessions (listed in {:?})", started.elapsed());
    for (agent, (sessions, prompts, titled)) in ended {
        println!("  {agent:<9} sessions={sessions} prompts={prompts} with_title={titled}");
    }

    let mut skills: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for item in monitor.extensions() {
        for agent in &item.used_by {
            skills.entry(agent.clone()).or_default().0 += 1;
        }
        if item.used_by.len() > 1 {
            skills.entry("(shared)".into()).or_default().1 += 1;
        }
    }
    println!("skills and agents");
    for (agent, (items, shared)) in skills {
        println!("  {agent:<9} items={items} shared_entries={shared}");
    }

    if flag("--usage") {
        let (Some(config), cache) = (config_dir(), std::env::temp_dir().join("agent-dash-example-usage.json")) else {
            return;
        };
        let _ = std::fs::remove_file(&cache);
        let Ok(mut index) = UsageIndex::open_with(&config, cache.clone(), providers::others()) else {
            return;
        };
        index.set_hidden(["claude".to_string()]);
        let started = Instant::now();
        let read = index.update();
        println!(
            "usage of the other tools ({} files, {:?}, {:?})",
            index.files(),
            started.elapsed(),
            read.map(|bytes| bytes >> 20)
        );
        let query = Query {
            from: "2020-01-01".into(),
            to: "2099-12-31".into(),
            group: Grouping::Month,
            ..Query::default()
        };
        if let Ok(report) = index.report(&query, &local_time) {
            for source in &report.sources {
                println!(
                    "  {:<9} requests={} in={} out={} cache_read={} cost={}{}",
                    source.name,
                    source.messages,
                    source.usage.input,
                    source.usage.output,
                    source.usage.cache_read,
                    source.cost.map_or("-".to_string(), |cost| format!("{cost:.2}")),
                    if source.cost_partial { " (partial)" } else { "" },
                );
            }
            for model in &report.models {
                println!(
                    "  model {:<28} requests={} cost={}",
                    model.name,
                    model.messages,
                    model.cost.map_or("-".to_string(), |cost| format!("{cost:.2}"))
                );
            }
            println!("  months={} sessions_listed={}", report.series.len(), report.sessions.len());
        }
        let _ = std::fs::remove_file(&cache);
    }
}

fn verify_providers() {
    println!(
        "agent-dash {} on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let mut monitor = Monitor::default();
    monitor.snapshot();
    let running = monitor.session_keys();
    for provider in providers::all(config_dir()) {
        println!("{}", verify::check(provider.as_ref(), &running).line());
    }
}
