use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

/// Collects wall-clock frame durations between the `GatherFrameTimes` command
/// and the end of the run, then writes them as RON into the scenario workdir.
///
/// Wall time is used instead of [`Time`] because scenario runs force a fixed
/// frame delta, which would report a constant duration.
#[derive(Resource, Default)]
pub(super) struct FrameTimeGather {
    output: Option<FrameTimesOutput>,
}

impl FrameTimeGather {
    /// Starts a new gathering run into `name.ron` inside `workdir`.
    pub(super) fn start(&mut self, workdir: &Path, name: &str) {
        let Some(path) = resolve_output_path(workdir, name) else {
            warn!(
                "GatherFrameTimes needs a relative name inside the scenario workdir \
                 {workdir:?}, got {name:?}"
            );
            return;
        };
        if let Some(parent) = path.parent()
            && let Err(error) = fs::create_dir_all(parent)
        {
            warn!("Failed to create frame time output dir {parent:?}: {error}");
            return;
        }
        info!("Gathering frame times into {}", path.display());
        self.output = Some(FrameTimesOutput {
            path,
            samples: Vec::new(),
            last: None,
        });
    }

    fn record(&mut self) {
        let Some(output) = self.output.as_mut() else {
            return;
        };
        let now = Instant::now();
        let Some(last) = output.last.replace(now) else {
            return;
        };
        let micros = now.duration_since(last).as_micros();
        output
            .samples
            .push(u64::try_from(micros).unwrap_or(u64::MAX));
    }
}

struct FrameTimesOutput {
    path: PathBuf,
    samples: Vec<u64>,
    last: Option<Instant>,
}

impl Drop for FrameTimesOutput {
    fn drop(&mut self) {
        if let Err(error) = self.try_write_report() {
            warn!("{error}");
        }
    }
}

impl FrameTimesOutput {
    fn try_write_report(&self) -> Result<(), String> {
        if self.samples.is_empty() {
            return Err("GatherFrameTimes collected no frames, nothing written".to_string());
        }
        let ron = self.to_ron().map_err(|error| {
            format!(
                "Failed to serialize frame times for {}: {error}",
                self.path.display()
            )
        })?;
        fs::write(&self.path, ron).map_err(|error| {
            format!(
                "Failed to write frame times to {}: {error}",
                self.path.display()
            )
        })?;
        info!(
            "Wrote {} frame times to {} ({})",
            self.samples.len(),
            self.path.display(),
            self.summary()
        );
        Ok(())
    }

    fn to_ron(&self) -> Result<String, ron::Error> {
        let report = self.report();
        ron::ser::to_string_pretty(&report, ron::ser::PrettyConfig::default())
    }

    fn report(&self) -> FrameTimeReport {
        let samples_sec: Vec<f64> = self
            .samples
            .iter()
            .map(|micros| *micros as f64 / 1_000_000.0)
            .collect();
        let total_sec = samples_sec.iter().sum();
        let count = samples_sec.len();
        let min_sec = samples_sec.iter().copied().fold(f64::INFINITY, f64::min);
        let max_sec = samples_sec
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        FrameTimeReport {
            samples_sec,
            total_sec,
            avg_fps: if total_sec > 0.0 {
                count as f64 / total_sec
            } else {
                0.0
            },
            min_sec,
            max_sec,
        }
    }

    fn summary(&self) -> String {
        let report = self.report();
        let to_ms = |seconds: f64| seconds * 1000.0;
        let count = report.samples_sec.len();
        format!(
            "total {:.2} ms, min {:.2} ms, max {:.2} ms, mean {:.2} ms, avg {:.2} fps",
            to_ms(report.total_sec),
            to_ms(report.min_sec),
            to_ms(report.max_sec),
            to_ms(report.total_sec / count as f64),
            report.avg_fps,
        )
    }
}

/// Frame durations in seconds plus their aggregate.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct FrameTimeReport {
    samples_sec: Vec<f64>,
    total_sec: f64,
    avg_fps: f64,
    min_sec: f64,
    max_sec: f64,
}

fn resolve_output_path(workdir: &Path, name: &str) -> Option<PathBuf> {
    let name = Path::new(name);
    if name.is_absolute() || name.as_os_str().is_empty() {
        return None;
    }
    let mut path = workdir.join(name);
    if path.extension().is_none() {
        path.set_extension("ron");
    }
    Some(path)
}

/// Samples the wall-clock frame duration once per frame while a
/// [`FrameTimeGather`] is active.
pub(super) fn record_frame_times(mut gather: ResMut<FrameTimeGather>) {
    gather.record();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_name_gets_a_ron_extension() {
        let path = resolve_output_path(Path::new("out"), "flight");
        assert_eq!(path, Some(PathBuf::from("out/flight.ron")));
        let path = resolve_output_path(Path::new("out"), "flight.txt");
        assert_eq!(path, Some(PathBuf::from("out/flight.txt")));
    }

    #[test]
    fn absolute_output_is_rejected() {
        assert_eq!(resolve_output_path(Path::new("out"), "/tmp/flight"), None);
    }

    #[test]
    fn ron_lists_samples_and_seconds_summary() {
        let output = std::mem::ManuallyDrop::new(FrameTimesOutput {
            path: PathBuf::new(),
            samples: vec![1000, 2500],
            last: None,
        });
        let ron = output.to_ron().unwrap();
        let report: FrameTimeReport = ron::from_str(&ron).unwrap();
        assert_eq!(report.samples_sec, [0.001, 0.0025]);
        assert!((report.total_sec - 0.0035).abs() < 1e-12);
        assert!((report.avg_fps - 571.428_571_428_571_4).abs() < 1e-6);
        assert!((report.min_sec - 0.001).abs() < 1e-12);
        assert!((report.max_sec - 0.0025).abs() < 1e-12);
    }
}
