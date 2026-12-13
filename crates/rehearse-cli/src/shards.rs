//! `--shards`: which flows each device runs.

use rehearse_core::FlowSource;

/// The flows of each shard: `all`, every flow on each of `devices`; a number
/// `n`, the flows dealt in turn across `n` devices (fewer when there are
/// fewer flows), so neighbours in the list run side by side.
pub fn plan(how: &str, flows: Vec<FlowSource>, devices: usize) -> Result<Vec<Vec<FlowSource>>, String> {
    if devices == 0 {
        return Err("--shards runs on attached Android devices, and none is attached: `rehearse devices start` boots an emulator".into());
    }
    if how == "all" {
        return Ok(vec![flows; devices]);
    }
    let n: usize =
        how.parse().ok().filter(|n| *n >= 1).ok_or_else(|| format!("--shards {how}: a number of devices, or `all`"))?;
    if n > devices {
        return Err(format!(
            "--shards {n} needs {n} Android devices attached; {devices} {} (`rehearse devices start` boots another)",
            if devices == 1 { "is" } else { "are" }
        ));
    }
    let n = n.min(flows.len()).max(1);
    let mut shares = vec![Vec::new(); n];
    for (i, f) in flows.into_iter().enumerate() {
        shares[i % n].push(f);
    }
    Ok(shares)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn flows(n: usize) -> Vec<FlowSource> {
        (1..=n)
            .map(|i| FlowSource {
                file: format!("f{i}.yaml"),
                flow: rehearse_flow::Flow::from_yaml(&format!(
                    "name: f{i}\napp: {{ android: {{ apk: a.apk, package: dev.x }} }}\nsteps:\n  - wait: 1ms\n"
                ))
                .unwrap(),
            })
            .collect()
    }

    fn files(plan: &[Vec<FlowSource>]) -> Vec<Vec<&str>> {
        plan.iter().map(|s| s.iter().map(|f| f.file.as_str()).collect()).collect()
    }

    #[test]
    fn flows_dealt_in_turn() {
        let p = plan("2", flows(5), 3).unwrap();
        assert_eq!(files(&p), [vec!["f1.yaml", "f3.yaml", "f5.yaml"], vec!["f2.yaml", "f4.yaml"]]);
        assert_eq!(plan("4", flows(2), 4).unwrap().len(), 2, "no shard with nothing to run");
    }

    #[test]
    fn every_flow_on_each_device() {
        let p = plan("all", flows(2), 3).unwrap();
        assert_eq!(p.len(), 3);
        assert!(p.iter().all(|s| s.len() == 2));
    }

    #[test]
    fn more_shards_than_devices_says_so() {
        assert!(plan("3", flows(5), 2).unwrap_err().contains("needs 3 Android devices attached; 2 are"));
        assert!(plan("2", flows(5), 0).unwrap_err().contains("none is attached"));
        assert!(plan("x", flows(5), 2).unwrap_err().contains("a number of devices, or `all`"));
    }
}
