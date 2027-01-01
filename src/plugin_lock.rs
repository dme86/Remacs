//! Optional startup contract for managed snapshots, checked before adding
//! *any* search paths. Without a lock, keep the historical alphabetical order.
use crate::plugin_manager::Installed;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    sha: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dependencies: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lock {
    api: u32,
    plugins: BTreeMap<String, Pin>,
}

pub fn export(plugins: Vec<Installed>) -> io::Result<String> {
    let plugins = plugins
        .into_iter()
        .map(|p| {
            (
                p.name,
                Pin {
                    sha: p.sha,
                    dependencies: vec![],
                },
            )
        })
        .collect();
    Ok(serde_json::to_string_pretty(&Lock { api: 1, plugins })?)
}

pub fn resolve(
    dir: &Path,
    installed: &mut [Installed],
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let path = dir.join("plugins.lock.json");
    installed.sort_by(|a, b| a.name.cmp(&b.name));
    let bytes = match std::fs::metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => {
            std::fs::read(path).map_err(|e| e.to_string())?
        }
        _ => return Err("invalid plugins.lock.json".into()),
    };
    let lock: Lock = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if lock.api != 1 {
        return Err("unsupported plugin API".into());
    }
    for plugin in installed.iter() {
        let pin = lock
            .plugins
            .get(&plugin.name)
            .ok_or_else(|| format!("unlocked plugin {}", plugin.name))?;
        if pin.sha != plugin.sha {
            return Err(format!("commit mismatch for {}", plugin.name));
        }
    }
    if lock.plugins.len() != installed.len() {
        return Err("missing locked plugins".into());
    }
    let mut order = BTreeMap::new();
    while order.len() < installed.len() {
        let name = lock
            .plugins
            .iter()
            .find(|(name, pin)| {
                !order.contains_key(*name)
                    && pin.dependencies.iter().all(|dep| order.contains_key(dep))
            })
            .ok_or("missing or cyclic plugin dependency")?
            .0;
        order.insert(name.clone(), order.len());
    }
    installed.sort_by_key(|plugin| order[&plugin.name]);
    Ok(lock
        .plugins
        .into_iter()
        .map(|(name, pin)| (name, pin.dependencies))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lock_validates_graph_before_loading() {
        let dir = tempfile::tempdir().unwrap();
        let mut plugins = ["a", "b"].map(|name| Installed {
            name: name.into(),
            root: dir.path().to_owned(),
            entry: "init.lua".into(),
            sha: "abc".into(),
        });
        let mut lock: Lock = serde_json::from_str(&export(plugins.to_vec()).unwrap()).unwrap();
        let write = |l: &Lock| {
            std::fs::write(
                dir.path().join("plugins.lock.json"),
                serde_json::to_vec(l).unwrap(),
            )
            .unwrap()
        };
        lock.plugins
            .get_mut("a")
            .unwrap()
            .dependencies
            .push("b".into());
        write(&lock);
        resolve(dir.path(), &mut plugins).unwrap();
        assert_eq!(plugins[0].name, "b");
        plugins[0].sha = "other".into();
        assert!(resolve(dir.path(), &mut plugins).is_err());
        plugins[0].sha = "abc".into();
        lock.plugins
            .get_mut("b")
            .unwrap()
            .dependencies
            .push("a".into());
        write(&lock);
        assert!(resolve(dir.path(), &mut plugins).is_err());
    }
}
