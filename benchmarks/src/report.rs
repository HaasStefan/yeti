use crate::disk::{Bytes, data_options};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use yeti_bench::{Method, Profile, STAGES, Stage, Timing};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    pub revision: String,
    pub image: String,
    pub kernel: String,
    pub git: String,
    pub rustc: String,
    pub agent: String,
    pub geometry: String,
    pub ext4: String,
    pub capacity: u64,
    pub profile: Profile,
    pub modules: usize,
    pub binary_bytes: usize,
    pub commit: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub conditions: Conditions,
    pub boot_id: String,
    pub method: Method,
    pub count: usize,
    pub trial: usize,
    pub samples: Vec<Sample>,
    pub peak_bytes: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub stage: Stage,
    pub operation_ns: u64,
    pub flush_ns: u64,
    pub total_ns: u64,
    pub bytes: Bytes,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub delta_bytes: i64,
    pub unexplained_bytes: i64,
}

impl Sample {
    fn total(bytes: &Bytes) -> Result<u64> {
        let values = serde_json::to_value(bytes)?;
        let mut total = 0;
        for n in values
            .as_object()
            .unwrap()
            .values()
            .filter_map(Value::as_u64)
        {
            ensure!(n % 512 == 0 && n <= (1 << 50), "invalid block count");
            total += n;
        }
        Ok(total)
    }

    pub fn new(
        stage: Stage,
        timing: Timing,
        bytes: Bytes,
        used_bytes: u64,
        initial: Option<&Sample>,
    ) -> Result<Self> {
        let total_bytes = Self::total(&bytes)?;
        let delta_bytes = initial.map_or(0, |s| total_bytes as i64 - s.total_bytes as i64);
        let unexplained_bytes =
            initial.map_or(0, |s| used_bytes as i64 - s.used_bytes as i64 - delta_bytes);
        Ok(Self {
            stage,
            operation_ns: timing.operation_ns,
            flush_ns: timing.flush_ns,
            total_ns: timing.operation_ns + timing.flush_ns,
            bytes,
            total_bytes,
            used_bytes,
            delta_bytes,
            unexplained_bytes,
        })
    }
}

pub fn valid_revision(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Record {
    pub fn validate(&self) -> Result<()> {
        let c = &self.conditions;
        ensure!(valid_revision(&c.revision) && c.commit == c.profile.commit());
        ensure!(!self.boot_id.is_empty() && !c.image.is_empty() && !c.kernel.is_empty());
        ensure!(!c.git.is_empty() && !c.rustc.is_empty());
        ensure!(
            matches!(c.ext4.split_whitespace().collect::<Vec<_>>().as_slice(),
                ["shared", options, _] if data_options(options)),
            "invalid data mount conditions"
        );
        ensure!(!c.agent.is_empty() && !c.geometry.is_empty());
        ensure!(c.profile.dimensions() == (c.modules, c.binary_bytes));
        ensure!(
            c.profile.counts().contains(&self.count)
                && (1..=c.profile.trials()).contains(&self.trial)
        );
        ensure!(c.capacity <= (1 << 50) && self.samples.len() == STAGES.len());
        let first = &self.samples[0];
        for (stage, s) in STAGES.into_iter().zip(&self.samples) {
            ensure!(s.stage == stage && s.used_bytes <= c.capacity);
            ensure!(s.operation_ns > 0 && s.flush_ns > 0);
            ensure!(s.operation_ns.checked_add(s.flush_ns) == Some(s.total_ns));
            let b = &s.bytes;
            ensure!(s.total_bytes == Sample::total(b)? && s.total_bytes <= s.used_bytes);
            ensure!(s.delta_bytes == s.total_bytes as i64 - first.total_bytes as i64);
            ensure!(
                s.unexplained_bytes
                    == s.used_bytes as i64 - first.used_bytes as i64 - s.delta_bytes
            );
            ensure!(b.dependencies == 0 && b.retained == 0 && b.source_git > 0);
            ensure!(b.source > 0 && b.source == first.bytes.source);
            let live = !matches!(stage, Stage::Initial | Stage::Cleanup);
            ensure!(b.workspaces.len() == if live { self.count } else { 0 });
            let mut sums = [0; 3];
            for (i, (name, row)) in b.workspaces.iter().enumerate() {
                ensure!(*name == format!("bench{i:02}"));
                ensure!(row.private_git > 0 && row.working > 0);
                ensure!((row.outputs > 0) == (stage == Stage::Build));
                for (sum, n) in sums
                    .iter_mut()
                    .zip([row.private_git, row.working, row.outputs])
                {
                    ensure!(n % 512 == 0 && n <= s.total_bytes);
                    *sum += n;
                }
            }
            ensure!(sums == [b.private_git, b.working, b.outputs]);
            if self.method == Method::Git || stage == Stage::Initial {
                ensure!(b.base == 0 && b.objects == 0);
            } else if live {
                ensure!(b.base > 0 && b.objects > 0);
            }
        }
        ensure!(self.samples.iter().map(|s| s.total_bytes).max() == Some(self.peak_bytes));
        Ok(())
    }

    fn metrics(&self) -> BTreeMap<String, i128> {
        let mut map = BTreeMap::from([("peak_bytes".to_owned(), self.peak_bytes as i128)]);
        for sample in &self.samples {
            let data = json!(sample);
            let stage = data["stage"].as_str().unwrap();
            for (key, value) in data
                .as_object()
                .unwrap()
                .iter()
                .chain(data["bytes"].as_object().unwrap())
            {
                if let Some(n) = value.as_number() {
                    map.insert(format!("{stage}.{key}"), n.as_i128().unwrap());
                }
            }
        }
        map
    }
}

pub fn summarize(profile: Profile, revision: &str, records: &[Record]) -> Result<Value> {
    ensure!(
        records.len() == 2 * profile.counts().len() * profile.trials(),
        "incomplete trial matrix"
    );
    let conditions = &records[0].conditions;
    ensure!(
        conditions.profile == profile && conditions.revision == revision,
        "wrong profile or revision"
    );
    let mut boots = HashSet::new();
    for record in records {
        record.validate()?;
        ensure!(boots.insert(&record.boot_id), "reused VM");
        ensure!(
            record.conditions == *conditions,
            "unequal benchmark conditions"
        );
    }
    let mut groups = Vec::new();
    for method in [Method::Git, Method::Yeti] {
        let mut previous: Option<(usize, BTreeMap<String, Value>)> = None;
        for &count in profile.counts() {
            let mut rows: Vec<_> = records
                .iter()
                .filter(|r| r.method == method && r.count == count)
                .collect();
            rows.sort_by_key(|r| r.trial);
            ensure!(
                rows.iter().map(|r| r.trial).eq(1..=profile.trials()),
                "duplicate or missing trial"
            );
            let metrics: Vec<_> = rows.iter().map(|r| r.metrics()).collect();
            let mut summary = BTreeMap::new();
            for key in metrics[0].keys() {
                let mut values: Vec<_> = metrics.iter().map(|m| m[key]).collect();
                values.sort();
                summary.insert(
                    key.clone(),
                    json!({
                        "min": values[0], "median":values[values.len()/2], "max":values.last()
                    }),
                );
            }
            let mut marginal = BTreeMap::new();
            if let Some((prior_count, prior)) = previous {
                for (key, value) in &summary {
                    if key.ends_with(".delta_bytes") {
                        let diff = value["median"].as_f64().unwrap()
                            - prior[key]["median"].as_f64().unwrap();
                        marginal.insert(key, diff / (count - prior_count) as f64);
                    }
                }
            }
            groups.push(
                json!({"method":method,"count":count,"metrics":summary,"marginal_bytes":marginal}),
            );
            previous = Some((count, summary));
        }
    }
    Ok(json!({"conditions":conditions,"groups":groups}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(method: Method, count: usize, trial: usize) -> Result<Record> {
        let profile = Profile::Full;
        let (modules, binary_bytes) = profile.dimensions();
        let conditions = Conditions {
            revision: "1".repeat(40),
            image: "vm".into(),
            kernel: "linux".into(),
            git: "git".into(),
            rustc: "rustc".into(),
            agent: "bench".into(),
            geometry: "4096:1048576".into(),
            ext4: "shared rw,nodev,nosuid rw".into(),
            capacity: 1 << 33,
            profile,
            modules,
            binary_bytes,
            commit: profile.commit().into(),
        };
        let mut samples = Vec::new();
        for stage in STAGES {
            let mut bytes = Bytes {
                source: 1 << 28,
                source_git: 1 << 23,
                ..Bytes::default()
            };
            if !matches!(stage, Stage::Initial | Stage::Cleanup) {
                bytes.private_git = count as u64 * 4096;
                bytes.working = count as u64 * 8192;
                if method == Method::Yeti {
                    bytes.base = bytes.source;
                    bytes.objects = bytes.source_git;
                }
                if stage == Stage::Build {
                    bytes.outputs = count as u64 * 4096;
                }
                for i in 0..count {
                    let row = bytes.workspaces.entry(format!("bench{i:02}")).or_default();
                    row.private_git = 4096;
                    row.working = 8192;
                    row.outputs = bytes.outputs / count as u64;
                }
            }
            let used = Sample::total(&bytes)? + 4096;
            samples.push(Sample::new(
                stage,
                Timing {
                    operation_ns: trial as u64,
                    flush_ns: [10, 1, 5][trial - 1],
                },
                bytes,
                used,
                samples.first(),
            )?);
        }
        Ok(Record {
            conditions,
            boot_id: format!("{method:?}-{count}-{trial}"),
            method,
            count,
            trial,
            peak_bytes: samples[4].total_bytes,
            samples,
        })
    }

    #[test]
    fn perf_01_release_matrix() -> Result<()> {
        let mut records = Vec::new();
        for method in [Method::Git, Method::Yeti] {
            for count in [1, 2, 16] {
                for trial in [2, 3, 1] {
                    records.push(record(method, count, trial)?);
                }
            }
        }
        let summary = |rows: &[Record]| summarize(Profile::Full, &"1".repeat(40), rows);
        let groups = &summary(&records)?["groups"];
        assert_eq!(
            groups[0]["metrics"]["create.operation_ns"],
            json!({"min":1,"median":2,"max":3})
        );
        assert_eq!(
            groups[0]["metrics"]["create.total_ns"],
            json!({"min":3,"median":8,"max":11})
        );
        assert_eq!(groups[2]["marginal_bytes"]["build.delta_bytes"], 16384.0);
        assert!(summary(&records[1..]).is_err());
        records[0].trial = 1;
        assert!(summary(&records).is_err());
        records[0].trial = 2;
        records[0].conditions.kernel = "different".into();
        assert!(summary(&records).is_err());
        records[0].conditions.kernel = "linux".into();
        records[0].samples[1].flush_ns = 0;
        assert!(summary(&records).is_err());
        records[0].samples[1].flush_ns = 1;
        records[0].samples[4].bytes.outputs = 0;
        assert!(summary(&records).is_err());
        Ok(())
    }
}
