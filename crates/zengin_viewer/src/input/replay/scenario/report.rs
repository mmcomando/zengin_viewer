//! Per-scenario run results, timed and printed as a summary when the last
//! scenario ends.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::prelude::*;

/// Results of the scenarios replayed in this run, in execution order.
#[derive(Resource, Default)]
pub(crate) struct ScenarioReport {
    /// Wall-clock start of the run, set when the first scenario starts.
    started: Option<Instant>,
    /// The scenario that is currently running.
    current: Option<RunningScenario>,
    /// Finished scenarios.
    entries: Vec<ScenarioResult>,
}

struct RunningScenario {
    id: PathBuf,
    started: Instant,
    /// Number of collected test failures when the scenario started, so failures
    /// are attributed to the scenario that caused them.
    failures_before: usize,
}

pub(super) struct ScenarioResult {
    id: PathBuf,
    passed: bool,
    duration: Duration,
    /// Kinds of failed checks (`log`, `screen`, `test`), deduplicated.
    kinds: Vec<&'static str>,
}

impl ScenarioReport {
    /// Starts timing a scenario. The first call also starts the run timer.
    pub(super) fn start(&mut self, id: PathBuf, failures_before: usize) {
        self.started.get_or_insert_with(Instant::now);
        self.current = Some(RunningScenario {
            id,
            started: Instant::now(),
            failures_before,
        });
    }

    /// Records the finished scenario. `failures` is the collected failure list
    /// including earlier scenarios; only the entries added since this scenario
    /// started belong to it.
    pub(super) fn finish(&mut self, failures: &[String]) {
        let Some(running) = self.current.take() else {
            return;
        };
        let new_failures = failures.get(running.failures_before..).unwrap_or(&[]);
        let mut kinds = Vec::new();
        for reason in new_failures {
            let kind = failure_kind(reason);
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        self.entries.push(ScenarioResult {
            id: running.id,
            passed: new_failures.is_empty(),
            duration: running.started.elapsed(),
            kinds,
        });
    }

    /// Prints the per-scenario status and durations plus the totals.
    pub(super) fn print_summary(&self) {
        let total: Duration = self.entries.iter().map(|entry| entry.duration).sum();
        let wall = self.started.map_or(total, |started| started.elapsed());
        let passed = self.entries.iter().filter(|entry| entry.passed).count();
        let failed = self.entries.len().saturating_sub(passed);

        println!();
        println!("=== Scenario summary ===");
        for entry in &self.entries {
            let status = if entry.passed { "PASS" } else { "FAIL" };
            let mut kinds = String::new();
            for kind in &entry.kinds {
                kinds.push_str("  [");
                kinds.push_str(kind);
                kinds.push(']');
            }
            println!(
                "  {status}  {:>8.2}s  {}{kinds}",
                entry.duration.as_secs_f64(),
                entry.id.display()
            );
        }
        println!(
            "  {passed} passed, {failed} failed of {}",
            self.entries.len()
        );
        println!(
            "  total {:.2}s (sum), {:.2}s (wall clock)",
            total.as_secs_f64(),
            wall.as_secs_f64()
        );
    }
}

/// Classifies a failure for the summary: log assertion, screenshot comparison or
/// other test failure.
fn failure_kind(reason: &str) -> &'static str {
    let lower = reason.to_ascii_lowercase();
    if lower.starts_with("testlog") {
        "log"
    } else if lower.contains("screenshot") {
        "screen"
    } else {
        "test"
    }
}

#[cfg(test)]
mod tests {
    use super::{ScenarioReport, failure_kind};
    use std::path::PathBuf;

    #[test]
    fn failures_are_attributed_to_the_scenario_that_caused_them() {
        let mut report = ScenarioReport::default();
        report.start(PathBuf::from("first"), 0);
        report.finish(&[]);
        report.start(PathBuf::from("second"), 0);
        report.finish(&[String::from("TestLogExists did not match")]);

        assert!(report.entries[0].passed);
        assert!(report.entries[0].kinds.is_empty());
        assert!(!report.entries[1].passed);
        assert_eq!(report.entries[1].kinds, ["log"]);
    }

    #[test]
    fn failure_kinds_are_classified() {
        assert_eq!(failure_kind("TestLogExists did not match"), "log");
        assert_eq!(
            failure_kind("Screenshot /x/00.png differs from the reference"),
            "screen"
        );
        assert_eq!(failure_kind("something else"), "test");
    }
}
