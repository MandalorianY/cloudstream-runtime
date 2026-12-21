//! Optional, local-only architecture evidence. Never persist raw compiler messages.
use archunit::{metrics_in, project_graph_in};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::process::Command;
use std::{env, fs};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Scores = BTreeMap<String, Vec<u32>>;

// Clippy only reports functions above its threshold. Compare sorted scores per
// file, not line numbers: inserting a comment must not produce a regression.
fn complexity(root: &Path) -> Result<Scores> {
    let output = Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "clippy",
            "--locked",
            "--workspace",
            "--lib",
            "--no-deps",
            "--message-format=json",
            "--",
            "-W",
            "clippy::cognitive_complexity",
        ])
        .output()?;
    if !output.status.success() {
        return Err(
            "cargo clippy failed; run cargo clippy --locked --workspace --lib --no-deps directly"
                .into(),
        );
    }
    let mut scores = Scores::new();
    for line in output
        .stdout
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
    {
        let diagnostic: Value = serde_json::from_slice(line)?;
        let msg = &diagnostic["message"];
        if msg["code"]["code"] != "clippy::cognitive_complexity" {
            continue;
        }
        let file = msg["spans"]
            .as_array()
            .and_then(|spans| spans.iter().find(|s| s["is_primary"] == true))
            .and_then(|s| s["file_name"].as_str())
            .ok_or("missing Clippy span")?;
        let path = Path::new(file);
        let relative = if path.is_absolute() {
            path.strip_prefix(root)?
        } else {
            path
        };
        let score = msg["message"]
            .as_str()
            .and_then(|s| s.rsplit_once('('))
            .and_then(|(_, tail)| tail.split_once('/'))
            .ok_or("unrecognized Clippy score")?
            .0
            .parse()?;
        scores
            .entry(relative.to_string_lossy().replace('\\', "/"))
            .or_default()
            .push(score);
    }
    for values in scores.values_mut() {
        values.sort_unstable_by(|a, b| b.cmp(a));
    }
    Ok(scores)
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = root.join("build/architecture");
    fs::create_dir_all(&dir)?;
    let scores = complexity(root)?;
    let mut regressions = Vec::new();
    if let Some(path) = env::args_os().nth(1) {
        let previous: Scores = serde_json::from_slice(&fs::read(path)?)?;
        for (file, values) in &scores {
            let old = previous.get(file).map(Vec::as_slice).unwrap_or_default();
            if values
                .iter()
                .enumerate()
                .any(|(i, v)| old.get(i).is_none_or(|before| v > before))
            {
                regressions.push(format!("{file}: {old:?} -> {values:?}"));
            }
        }
        for change in &regressions {
            eprintln!("Complexity increased: {change}");
        }
        println!(
            "{} files with higher or new above-threshold scores",
            regressions.len()
        );
    }
    let graph = project_graph_in(root);
    graph.export_as_json(dir.join("dependencies.json"))?;
    graph
        .collapse_to_folder_depth(2)
        .export_as_mermaid(dir.join("layers.mmd"))?;
    let mut metrics = BTreeMap::new();
    for m in metrics_in(root).distance().instability().measure()? {
        let d = m.subject().as_distance().unwrap();
        metrics.insert(
            m.identifier().to_owned(),
            json!({
                "incoming": d.afferent_coupling(), "outgoing": d.efferent_coupling(),
                "instability": m.value(), "statements": d.file().statements()
            }),
        );
    }
    let mut cohesion = Vec::new();
    for m in metrics_in(root).lcom().lcom4().measure()? {
        let t = m.subject().as_type().unwrap();
        if t.methods().len() >= 2 {
            cohesion.push(json!({"file": t.file_path(), "type": t.name(),
                "methods": t.methods().len(), "lcom4": m.value()}));
        }
    }
    let report = json!({"files":metrics, "types":cohesion, "complexity_increases":regressions});
    fs::write(
        dir.join("metrics.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    fs::write(
        dir.join("complexity.json"),
        serde_json::to_vec_pretty(&scores)?,
    )?;
    println!("build/architecture: {} files, {} types with multiple methods, {} files above Clippy's threshold",metrics.len(),cohesion.len(), scores.len());
    Ok(())
}
