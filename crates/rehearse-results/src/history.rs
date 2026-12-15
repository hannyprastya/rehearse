//! Past runs, read back from their folders: the list of them, one in full,
//! and the steps that pass in one run and fail in another.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rehearse_ports::events::StepStatus;
use serde::Serialize;

use crate::{RunDoc, safe_relative};

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// A run, in a line.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PastRun {
    /// Its folder under the results folder, with `/` between parts (a shard's has two).
    pub run: String,
    pub time: String,
    pub platform: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// The workspace's plan it ran, when one was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub rehearse: String,
    /// As text: a page's numbers can't hold every seed exactly.
    #[serde(serialize_with = "as_text")]
    pub seed: u64,
    pub passed: usize,
    pub failed: usize,
    /// Of those passed, how many failed first and passed when run again.
    #[serde(skip_serializing_if = "is_zero")]
    pub flaky: usize,
    pub duration_ms: u64,
    /// The flows it ran, by file.
    pub files: Vec<String>,
    /// It was a session, not `rehearse test`: its steps were a person's or an
    /// agent's, taken as they went, so it says nothing of whether flows pass.
    pub session: bool,
}

fn as_text<S: serde::Serializer>(n: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&n.to_string())
}

/// A step that neither always passes nor always fails.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlakyStep {
    pub file: String,
    pub flow: String,
    pub platform: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    pub step: Vec<usize>,
    pub text: String,
    pub passed: usize,
    pub failed: usize,
    /// How its last failure read.
    pub failure: Option<String>,
    /// Its results, the oldest first: whether it passed.
    pub results: Vec<bool>,
}

/// The run folders under `output`, the newest first, each with its `run.json`
/// (a run still going, or killed, has none).
fn folders(output: &Path) -> Vec<(String, PathBuf)> {
    let inside = |dir: &Path| -> Vec<(String, PathBuf)> {
        let mut all: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
            .map(|d| {
                d.filter_map(Result::ok)
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                    .collect()
            })
            .unwrap_or_default();
        all.sort();
        all
    };
    let mut out = Vec::new();
    for (name, dir) in inside(output).into_iter().rev() {
        if dir.join("run.json").is_file() {
            out.push((name, dir));
            continue;
        }
        // `--shards` writes a run per device, in a folder each.
        for (shard, dir) in inside(&dir) {
            if dir.join("run.json").is_file() {
                out.push((format!("{name}/{shard}"), dir));
            }
        }
    }
    out
}

fn read(dir: &Path) -> Option<RunDoc> {
    serde_json::from_slice(&std::fs::read(dir.join("run.json")).ok()?).ok()
}

fn is_session(dir: &Path) -> bool {
    dir.join("session.json").exists()
}

/// The last runs, the newest first.
pub fn past_runs(output: &Path, last: usize) -> Vec<PastRun> {
    folders(output)
        .into_iter()
        .filter_map(|(run, dir)| {
            let d = read(&dir)?;
            Some(PastRun {
                run,
                time: d.time,
                platform: d.platform,
                environment: d.environment,
                plan: d.plan,
                rehearse: d.rehearse,
                seed: d.seed,
                passed: d.passed,
                failed: d.failed,
                flaky: d.flaky,
                duration_ms: d.duration_ms,
                files: d.flows.into_iter().map(|f| f.file).collect(),
                session: is_session(&dir),
            })
        })
        .take(last)
        .collect()
}

/// A run in full, by the name [`past_runs`] gives it.
pub fn past_run(output: &Path, run: &str) -> Option<RunDoc> {
    read(&safe_relative(output, run)?)
}

/// The steps of the last runs whose result went back and forth: passed, failed
/// and passed again, or the other way. One that began to fail, or was fixed, changed once and is
/// not among them. A step edited since is another step.
pub fn flaky_steps(output: &Path, last: usize) -> Vec<FlakyStep> {
    type Key = (String, String, Option<String>, Vec<usize>, String);
    let mut seen: BTreeMap<Key, FlakyStep> = BTreeMap::new();
    let mut runs: Vec<RunDoc> = folders(output)
        .into_iter()
        .filter(|(_, dir)| !is_session(dir))
        .filter_map(|(_, dir)| read(&dir))
        .take(last)
        .collect();
    runs.reverse();
    for run in runs {
        for flow in run.flows {
            for s in flow.steps {
                let passed = match s.status {
                    Some(StepStatus::Passed) => true,
                    Some(StepStatus::Failed | StepStatus::Warned) => false,
                    _ => continue,
                };
                let key =
                    (flow.file.clone(), run.platform.clone(), run.environment.clone(), s.step.clone(), s.text.clone());
                let f = seen.entry(key).or_insert_with(|| FlakyStep {
                    file: flow.file.clone(),
                    flow: flow.name.clone(),
                    platform: run.platform.clone(),
                    environment: run.environment.clone(),
                    step: s.step,
                    text: s.text,
                    passed: 0,
                    failed: 0,
                    failure: None,
                    results: Vec::new(),
                });
                f.results.push(passed);
                if passed {
                    f.passed += 1;
                } else {
                    f.failed += 1;
                    f.failure = s.failure.map(|x| format!("{}: {}", x.code, x.message));
                }
            }
        }
    }
    let mut out: Vec<FlakyStep> =
        seen.into_values().filter(|f| f.results.windows(2).filter(|w| w[0] != w[1]).count() > 1).collect();
    out.sort_by(|a, b| b.failed.cmp(&a.failed).then_with(|| a.file.cmp(&b.file)));
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{FlowDoc, StepDoc};

    fn run(root: &Path, name: &str, steps: &[(&str, StepStatus)]) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let steps = steps
            .iter()
            .enumerate()
            .map(|(i, (text, status))| StepDoc {
                step: vec![i + 1],
                text: (*text).into(),
                status: Some(*status),
                ..StepDoc::default()
            })
            .collect();
        let doc = RunDoc {
            platform: "web".into(),
            flows: vec![FlowDoc { file: "flows/a.yaml".into(), name: "A".into(), steps, ..FlowDoc::default() }],
            ..RunDoc::default()
        };
        std::fs::write(dir.join("run.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
        dir
    }

    #[test]
    fn a_step_is_flaky_when_its_result_goes_back_and_forth() {
        use StepStatus::{Failed, Passed};
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        run(r, "1", &[("back and forth", Passed), ("fixed", Failed), ("broken", Passed)]);
        run(r, "2", &[("back and forth", Failed), ("fixed", Passed), ("broken", Passed)]);
        run(r, "3", &[("back and forth", Passed), ("fixed", Passed), ("broken", Failed)]);
        let session = run(r, "4", &[("back and forth", Failed)]);
        std::fs::write(session.join("session.json"), "{}").unwrap();
        std::fs::create_dir_all(r.join("5")).unwrap();

        let flaky = flaky_steps(r, 50);
        assert_eq!(flaky.len(), 1, "{flaky:?}");
        assert_eq!(flaky[0].text, "back and forth");
        assert_eq!(flaky[0].results, [true, false, true]);

        let runs = past_runs(r, 50);
        assert_eq!(runs.iter().map(|r| r.run.as_str()).collect::<Vec<_>>(), ["4", "3", "2", "1"]);
        assert!(runs[0].session && !runs[1].session);
        assert_eq!(past_runs(r, 2).len(), 2);
    }

    #[test]
    fn a_shards_run_is_found_in_its_folder_and_nothing_outside_the_results_is() {
        let root = tempfile::tempdir().unwrap();
        let out = root.path().join("rehearse-results");
        run(&out, "1/shard-1", &[("x", StepStatus::Passed)]);
        run(root.path(), "elsewhere", &[("x", StepStatus::Passed)]);
        assert_eq!(past_runs(&out, 5)[0].run, "1/shard-1");
        assert!(past_run(&out, "1/shard-1").is_some());
        assert!(past_run(&out, "../elsewhere").is_none());
    }
}
