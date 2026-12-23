use serde::{Deserialize, Deserializer};

/// The engines are written in Go, where an empty list or a missing value is encoded as `null`.
fn null_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// One reading of `status --json`. Fields an engine does not report stay `None` or empty.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Status {
    pub host: Option<String>,
    pub uptime: Option<String>,
    pub hardware: Option<Hardware>,
    pub health_score: Option<i64>,
    pub health_score_msg: Option<String>,
    pub cpu: Option<Cpu>,
    pub memory: Option<Memory>,
    #[serde(default, deserialize_with = "null_default")]
    pub disks: Vec<Disk>,
    #[serde(default, deserialize_with = "null_default")]
    pub batteries: Vec<Battery>,
    #[serde(default, deserialize_with = "null_default")]
    pub top_processes: Vec<Process>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Hardware {
    pub model: Option<String>,
    pub cpu_model: Option<String>,
    pub total_ram: Option<String>,
    pub os_version: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Cpu {
    pub usage: f64,
    /// Not reported on Windows, which has no load average.
    pub load1: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
    pub used_percent: f64,
    pub pressure: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Disk {
    pub mount: String,
    pub used: u64,
    pub total: u64,
    pub used_percent: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Battery {
    pub percent: f64,
    pub status: Option<String>,
    pub health: Option<String>,
    pub cycle_count: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Process {
    pub pid: i64,
    pub name: String,
    pub cpu: f64,
    pub memory_bytes: Option<u64>,
}

/// The contents of one folder, from `analyze --json <path>`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Analysis {
    pub path: String,
    #[serde(default, deserialize_with = "null_default")]
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_status_with_nulls_unknown_and_missing_fields() {
        let status: Status = serde_json::from_str(
            r#"{"host":"box","cpu":{"usage":12.5,"per_core":null},"disks":null,"new_field":1,
                "batteries":[{"percent":80,"cycle_count":3}],"top_processes":[]}"#,
        )
        .unwrap();
        assert_eq!(status.cpu.unwrap().load1, None);
        assert!(status.disks.is_empty());
        assert_eq!(status.batteries[0].percent, 80.0);
        assert!(status.memory.is_none());
    }

    #[test]
    fn reads_an_empty_folder() {
        let analysis: Analysis = serde_json::from_str(r#"{"path":"/tmp","entries":null}"#).unwrap();
        assert!(analysis.entries.is_empty());
    }
}
