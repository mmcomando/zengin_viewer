//! Managing the scenario output directory between runs.

use std::fs;
use std::path::Path;

use bevy::log::warn;

/// Resets the scenario workdir so everything left in it was produced by
/// this run, not by an earlier one. The workdir itself is kept in place, only
/// its entries are removed, since editors and file watchers dislike watched
/// directories disappearing.
pub(super) fn reset_scenario_workdir(workdir: &Path) {
    let entries = match fs::read_dir(workdir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            create_scenario_workdir(workdir);
            return;
        }
        Err(error) => {
            warn!("Failed to read scenario workdir {workdir:?}: {error}");
            return;
        }
    };
    for entry in entries {
        match entry {
            Ok(entry) => remove_scenario_output(&entry.path()),
            Err(error) => warn!("Failed to read entry of scenario workdir {workdir:?}: {error}"),
        }
    }
}

/// Creates the scenario workdir, warning when it cannot be created.
fn create_scenario_workdir(workdir: &Path) {
    if let Err(error) = fs::create_dir_all(workdir) {
        warn!("Failed to create scenario workdir {workdir:?}: {error}");
    }
}

/// Removes a single entry left from an earlier scenario run.
fn remove_scenario_output(path: &Path) {
    let result = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    if let Err(error) = result {
        warn!("Failed to remove old scenario output {path:?}: {error}");
    }
}
