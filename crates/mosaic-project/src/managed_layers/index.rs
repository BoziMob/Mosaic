//! Release-aware OpenEmbedded Layer Index lookup and reviewable Git source plans.

use super::{ManagedLayer, ManagedSource, checkout_branch, checkout_path, is_ancestor};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

const API: &str = "https://layers.openembedded.org/layerindex/api/";

#[derive(Debug, Clone)]
pub struct Candidate {
    pub name: String,
    pub summary: String,
    pub url: String,
    pub branch: Option<String>,
    pub subdir: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Item {
    id: u64,
    name: String,
    #[serde(default)]
    summary: String,
    vcs_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Branch {
    id: u64,
    layer: u64,
    #[serde(default)]
    actual_branch: String,
    #[serde(default)]
    vcs_subdir: String,
    #[serde(default)]
    collection: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Dependency {
    layerbranch: u64,
    dependency: u64,
    required: bool,
}

#[derive(Debug, Clone)]
pub struct Catalog {
    release: String,
    items: Vec<Item>,
    branches: Vec<Branch>,
    dependencies: Vec<Dependency>,
}

impl Catalog {
    /// Fetch catalog metadata. Requires curl on the host; cancellation stops the child.
    pub fn load(release: &str, cancel: &dyn Fn() -> bool) -> Result<Self> {
        ensure!(
            !release.is_empty()
                && release
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c)),
            "invalid Yocto release"
        );
        Ok(Self {
            release: release.to_owned(),
            items: fetch("layerItems/", cancel)?,
            branches: fetch(
                &format!("layerBranches/?filter=branch__name%3A{release}"),
                cancel,
            )?,
            dependencies: fetch(
                &format!("layerDependencies/?filter=layerbranch__branch__name%3A{release}"),
                cancel,
            )?,
        })
    }

    pub fn search(&self, query: &str) -> Vec<Candidate> {
        let query = query.to_lowercase();
        let mut result: Vec<_> = self
            .items
            .iter()
            .filter(|item| {
                item.name.to_lowercase().contains(&query)
                    || item.summary.to_lowercase().contains(&query)
            })
            .map(|item| {
                let branch = self.branches.iter().find(|b| b.layer == item.id);
                Candidate {
                    name: item.name.clone(),
                    summary: item.summary.clone(),
                    url: item.vcs_url.clone(),
                    branch: branch.map(|b| {
                        if b.actual_branch.is_empty() {
                            self.release.clone()
                        } else {
                            b.actual_branch.clone()
                        }
                    }),
                    subdir: branch.map_or_else(|| ".".into(), |b| subdir(&b.vcs_subdir)),
                }
            })
            .collect();
        result.sort_by(|a, b| a.name.cmp(&b.name));
        result
    }
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub sources: Vec<ManagedSource>,
    pub affected: Vec<String>,
    pub warnings: Vec<String>,
    pub needs_bitbake: bool,
}

fn fetch<T: serde::de::DeserializeOwned>(
    endpoint: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<T>> {
    // Files avoid pipe backpressure while polling the network process for cancellation.
    let output = tempfile::tempfile()?;
    let errors = tempfile::tempfile()?;
    let mut child = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--connect-timeout",
            "15",
            "--max-time",
            "90",
            "--max-filesize",
            "16777216",
            &format!("{API}{endpoint}"),
        ])
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .spawn()
        .context("starting curl for the OpenEmbedded Layer Index")?;
    let status = loop {
        if cancel() {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Layer Index request cancelled");
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(Duration::from_millis(40));
    };
    use std::io::{Read, Seek};
    let mut errors = errors;
    errors.rewind()?;
    let mut message = String::new();
    errors.read_to_string(&mut message)?;
    ensure!(
        status.success(),
        "Layer Index request failed: {}",
        message.trim()
    );
    let mut output = output;
    output.rewind()?;
    let data: serde_json::Value =
        serde_json::from_reader(output).context("invalid Layer Index response")?;
    // The public API is unpaginated; refuse pagination rather than silently omit dependencies.
    ensure!(
        data.is_array(),
        "unexpected or paginated Layer Index response"
    );
    serde_json::from_value(data).context("invalid Layer Index records")
}

fn subdir(value: &str) -> String {
    if value.is_empty() {
        ".".into()
    } else {
        value.to_owned()
    }
}

/// Literal collection IDs from a layer directory or layer.conf. Dynamic expressions are
/// deliberately left for BitBake, never evaluated by the host.
pub fn collections(path: &Path) -> Result<Vec<String>> {
    let path = if path.is_dir() {
        path.join("conf/layer.conf")
    } else {
        path.to_owned()
    };
    Ok(literal(
        &fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?,
        "BBFILE_COLLECTIONS",
    )
    .unwrap_or_default())
}

fn literal(contents: &str, key: &str) -> Option<Vec<String>> {
    let joined = contents.replace("\\\n", " ");
    let mut result = None;
    for line in joined.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix(key) else {
            continue;
        };
        let rest = rest.trim_start();
        let (append, rest) = if let Some(rest) = rest.strip_prefix("+=") {
            (true, rest)
        } else if let Some(rest) = rest.strip_prefix("?=") {
            (false, rest)
        } else if let Some(rest) = rest.strip_prefix(":=") {
            (false, rest)
        } else if let Some(rest) = rest.strip_prefix('=') {
            (false, rest)
        } else {
            if rest.starts_with(':') {
                return None;
            }
            continue;
        };
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if quote != '\'' && quote != '"' {
            return None;
        }
        let end = rest[1..].find(quote)? + 1;
        let value = &rest[1..end];
        if value.contains('$') || value.contains('\\') {
            return None;
        }
        let values = value
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if append {
            result.get_or_insert_with(Vec::new).extend(values);
        } else {
            result = Some(values);
        }
    }
    result
}

fn provided(providers: &BTreeMap<String, Vec<String>>, scope: &[String], collection: &str) -> bool {
    if collection.is_empty() {
        return false;
    }
    if scope.is_empty() {
        !providers.is_empty()
            && providers
                .values()
                .all(|ids| ids.iter().any(|id| id == collection))
    } else {
        scope.iter().all(|variant| {
            providers
                .get(variant)
                .is_some_and(|ids| ids.iter().any(|id| id == collection))
        })
    }
}

fn expand<'a>(
    catalog: &'a Catalog,
    item: &'a Item,
    scope: &[String],
    providers: &BTreeMap<String, Vec<String>>,
    seen: &mut HashSet<u64>,
    result: &mut Vec<&'a Item>,
    requested: bool,
) -> Result<()> {
    if !seen.insert(item.id) {
        return Ok(());
    }
    if let Some(branch) = catalog.branches.iter().find(|b| b.layer == item.id) {
        if !requested
            && provided(
                providers,
                scope,
                branch.collection.as_deref().unwrap_or_default(),
            )
        {
            return Ok(());
        }
        for dependency in catalog
            .dependencies
            .iter()
            .filter(|d| d.layerbranch == branch.id && d.required)
        {
            let item = catalog
                .items
                .iter()
                .find(|i| i.id == dependency.dependency)
                .context("Layer Index dependency is missing")?;
            ensure!(
                catalog.branches.iter().any(|b| b.layer == item.id),
                "required dependency {} is unavailable for {}",
                item.name,
                catalog.release
            );
            expand(catalog, item, scope, providers, seen, result, false)?;
        }
    }
    result.push(item);
    Ok(())
}

fn scope_covers(existing: &[String], requested: &[String]) -> bool {
    existing.is_empty() || (!requested.is_empty() && requested.iter().all(|v| existing.contains(v)))
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_add(
    root: &Path,
    catalog: &Catalog,
    sources: &[ManagedSource],
    providers: &BTreeMap<String, Vec<String>>,
    name: &str,
    branch_override: Option<&str>,
    scope: &[String],
    add_dependencies: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Plan> {
    prepare_add_with_subdir(
        root,
        catalog,
        sources,
        providers,
        name,
        branch_override,
        None,
        scope,
        add_dependencies,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_add_with_subdir(
    root: &Path,
    catalog: &Catalog,
    sources: &[ManagedSource],
    providers: &BTreeMap<String, Vec<String>>,
    name: &str,
    branch_override: Option<&str>,
    subdir_override: Option<&str>,
    scope: &[String],
    add_dependencies: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Plan> {
    let item = catalog
        .items
        .iter()
        .find(|item| item.name == name)
        .context("layer is not in the Layer Index")?;
    let primary_url = item.vcs_url.as_str();
    let mut items = Vec::new();
    expand(
        catalog,
        item,
        scope,
        providers,
        &mut HashSet::new(),
        &mut items,
        true,
    )?;
    let mut plan = Plan {
        sources: sources.to_vec(),
        affected: Vec::new(),
        warnings: Vec::new(),
        needs_bitbake: false,
    };
    for item in items {
        ensure!(
            add_dependencies
                || item.name == name
                || plan
                    .sources
                    .iter()
                    .flat_map(|s| &s.layers)
                    .any(|l| l.name == item.name && scope_covers(&l.variants, scope)),
            "required dependency {} is missing; enable Add required dependencies",
            item.name
        );
        ensure!(!cancel(), "layer operation cancelled");
        if plan
            .sources
            .iter()
            .flat_map(|s| &s.layers)
            .any(|l| l.name == item.name && scope_covers(&l.variants, scope))
        {
            continue;
        }
        let indexed = catalog.branches.iter().find(|b| b.layer == item.id);
        let selected_branch = if item.name == name || item.vcs_url == primary_url {
            branch_override.filter(|s| !s.trim().is_empty())
        } else {
            None
        };
        let branch = selected_branch
            .or_else(|| {
                indexed.map(|b| {
                    if b.actual_branch.is_empty() {
                        catalog.release.as_str()
                    } else {
                        b.actual_branch.as_str()
                    }
                })
            })
            .with_context(|| {
                format!(
                    "{} has no {} mapping; enter a Git branch explicitly",
                    item.name, catalog.release
                )
            })?;
        if indexed.is_none()
            || selected_branch.is_some_and(|selected| {
                indexed.is_none_or(|b| {
                    selected
                        != if b.actual_branch.is_empty() {
                            &catalog.release
                        } else {
                            &b.actual_branch
                        }
                })
            })
        {
            plan.needs_bitbake = true;
            plan.warnings.push(format!(
                "{} uses the explicitly selected branch {branch}; BitBake validation is required",
                item.name
            ));
        }
        let dir = if item.name == name {
            subdir_override.filter(|s| !s.is_empty()).map(str::to_owned)
        } else {
            None
        }
        .unwrap_or_else(|| indexed.map_or_else(|| ".".into(), |b| subdir(&b.vcs_subdir)));
        ensure!(
            super::valid_subdir(&dir),
            "invalid repository-relative layer directory"
        );
        if let Some(source) = plan.sources.iter_mut().find(|s| s.url == item.vcs_url) {
            ensure!(
                source.branch == branch,
                "{} already tracks branch {}; one source cannot track two branches",
                item.vcs_url,
                source.branch
            );
            super::restore(
                root,
                std::slice::from_ref(source),
                source
                    .layers
                    .first()
                    .and_then(|l| l.variants.first())
                    .map(String::as_str),
                cancel,
            )?;
            if let Some(layer) = source.layers.iter_mut().find(|l| l.name == item.name) {
                if scope.is_empty() {
                    layer.variants.clear();
                } else {
                    for variant in scope {
                        if !layer.variants.contains(variant) {
                            layer.variants.push(variant.clone());
                        }
                    }
                }
            } else {
                source.layers.push(ManagedLayer {
                    name: item.name.clone(),
                    subdir: dir,
                    variants: scope.to_vec(),
                });
            }
        } else {
            let commit = checkout_branch(root, &item.vcs_url, branch, cancel)?;
            plan.sources.push(ManagedSource {
                url: item.vcs_url.clone(),
                branch: branch.to_owned(),
                commit,
                layers: vec![ManagedLayer {
                    name: item.name.clone(),
                    subdir: dir,
                    variants: scope.to_vec(),
                }],
            });
        }
        plan.affected.push(item.name.clone());
    }
    // A branch without an Index mapping may still use the conventional named sublayer.
    for source in &mut plan.sources {
        let checkout = checkout_path(root, &source.url, &source.commit);
        for layer in &mut source.layers {
            if plan.affected.contains(&layer.name)
                && !catalog.branches.iter().any(|b| {
                    catalog
                        .items
                        .iter()
                        .any(|i| i.id == b.layer && i.name == layer.name)
                })
                && layer.subdir == "."
                && !checkout.join("conf/layer.conf").is_file()
                && crate::valid_name(&layer.name)
                && checkout.join(&layer.name).join("conf/layer.conf").is_file()
            {
                layer.subdir = layer.name.clone();
            }
        }
    }
    validate_plan(root, catalog, &mut plan, branch_override.is_some())?;
    for source in &plan.sources {
        for layer in source
            .layers
            .iter()
            .filter(|l| plan.affected.contains(&l.name))
        {
            let dir = checkout_path(root, &source.url, &source.commit).join(&layer.subdir);
            let ids = collections(&dir)?;
            if providers.iter().any(|(variant, existing)| {
                (layer.variants.is_empty() || layer.variants.contains(variant))
                    && ids.iter().any(|id| existing.contains(id))
            }) {
                plan.needs_bitbake = true;
            }
        }
    }
    Ok(plan)
}

/// Update the complete repository so sibling layers retain one shared commit.
#[allow(clippy::too_many_arguments)]
pub fn prepare_update(
    root: &Path,
    catalog: &Catalog,
    sources: &[ManagedSource],
    providers: &BTreeMap<String, Vec<String>>,
    url: &str,
    add_dependencies: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Plan> {
    let previous = sources
        .iter()
        .find(|s| s.url == url)
        .context("unknown managed source")?;
    let commit = checkout_branch(root, url, &previous.branch, cancel)?;
    ensure!(
        is_ancestor(root, url, &previous.commit, &commit, cancel)?,
        "branch history was rewritten; refusing a non-fast-forward update"
    );
    let mut current = sources.to_vec();
    current.iter_mut().find(|s| s.url == url).unwrap().commit = commit;
    let mut plan = Plan {
        sources: current,
        affected: previous.layers.iter().map(|l| l.name.clone()).collect(),
        warnings: Vec::new(),
        needs_bitbake: false,
    };
    for layer in &previous.layers {
        if !catalog.items.iter().any(|item| item.name == layer.name) {
            plan.needs_bitbake = true;
            plan.warnings.push(format!("{} is no longer in the Layer Index; checked-out metadata requires BitBake validation", layer.name));
            continue;
        }
        let addition = prepare_add(
            root,
            catalog,
            &plan.sources,
            providers,
            &layer.name,
            Some(&previous.branch),
            &layer.variants,
            add_dependencies,
            cancel,
        )?;
        plan.sources = addition.sources;
        plan.affected.extend(addition.affected);
        plan.warnings.extend(addition.warnings);
        plan.needs_bitbake |= addition.needs_bitbake;
    }
    validate_plan(root, catalog, &mut plan, true)?;
    plan.affected.sort();
    plan.affected.dedup();
    plan.warnings.sort();
    plan.warnings.dedup();
    Ok(plan)
}

fn validate_plan(
    root: &Path,
    catalog: &Catalog,
    plan: &mut Plan,
    allow_incompatible: bool,
) -> Result<()> {
    super::validate(&plan.sources)?;
    super::validate_scopes(root, &plan.sources)?;
    for source in &plan.sources {
        for layer in &source.layers {
            if !plan.affected.contains(&layer.name) {
                continue;
            }
            let checkout = checkout_path(root, &source.url, &source.commit);
            let dir = checkout.join(&layer.subdir);
            let canonical = dir.canonicalize().context("locating checked-out layer")?;
            ensure!(
                canonical.starts_with(checkout.canonicalize()?),
                "layer directory escapes checkout"
            );
            let conf = dir
                .join("conf/layer.conf")
                .canonicalize()
                .context("layer lacks conf/layer.conf")?;
            ensure!(
                conf.starts_with(&canonical),
                "layer.conf escapes layer directory"
            );
            let text = fs::read_to_string(conf)?;
            // The Index is advisory. BitBake owns version constraints and expressions
            // in checked-out dependencies, including metadata newer than the Index.
            if text
                .lines()
                .any(|line| line.trim_start().starts_with("LAYERDEPENDS"))
            {
                plan.needs_bitbake = true;
            }
            let Some(ids) = literal(&text, "BBFILE_COLLECTIONS").filter(|ids| !ids.is_empty())
            else {
                plan.needs_bitbake = true;
                continue;
            };
            for id in ids {
                match literal(&text, &format!("LAYERSERIES_COMPAT_{id}")) {
                    Some(series) if series.iter().any(|s| s == &catalog.release) => {}
                    Some(_) => {
                        ensure!(
                            allow_incompatible,
                            "layer {} does not declare compatibility with {}; explicitly acknowledge the mismatch to continue",
                            layer.name,
                            catalog.release
                        );
                        plan.warnings.push(format!(
                            "{} does not declare {} compatibility",
                            layer.name, catalog.release
                        ));
                        plan.needs_bitbake = true;
                    }
                    None => plan.needs_bitbake = true,
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_mapping_required_closure_and_scoped_providers() {
        let catalog = Catalog {
            release: "wrynose".into(),
            items: serde_json::from_str(r#"[{"id":1,"name":"meta-one","vcs_url":"https://example.org/layers"},{"id":2,"name":"meta-two","vcs_url":"https://example.org/layers"},{"id":3,"name":"meta-optional","vcs_url":"https://example.org/optional"}]"#).unwrap(),
            branches: serde_json::from_str(r#"[{"id":11,"layer":1,"actual_branch":"vendor/stable","vcs_subdir":"meta-one","collection":"one"},{"id":12,"layer":2,"collection":"two"},{"id":13,"layer":3,"collection":"optional"}]"#).unwrap(),
            dependencies: serde_json::from_str(r#"[{"layerbranch":11,"dependency":2,"required":true},{"layerbranch":12,"dependency":1,"required":true},{"layerbranch":11,"dependency":3,"required":false}]"#).unwrap(),
        };
        let found = catalog.search("one");
        assert_eq!(found[0].branch.as_deref(), Some("vendor/stable"));
        assert_eq!(found[0].subdir, "meta-one");
        let mut result = Vec::new();
        expand(
            &catalog,
            &catalog.items[0],
            &[],
            &BTreeMap::new(),
            &mut HashSet::new(),
            &mut result,
            true,
        )
        .unwrap();
        assert_eq!(
            result.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["meta-two", "meta-one"]
        );
        let providers = BTreeMap::from([("a".into(), vec!["two".into()]), ("b".into(), vec![])]);
        assert!(provided(&providers, &["a".into()], "two"));
        assert!(!provided(&providers, &[], "two"));
        assert_eq!(
            literal(
                "BBFILE_COLLECTIONS += \"one two\"\nLAYERSERIES_COMPAT_one = \"wrynose\"",
                "BBFILE_COLLECTIONS"
            ),
            Some(vec!["one".into(), "two".into()])
        );
        assert!(
            literal(
                "BBFILE_COLLECTIONS = \"${SOMETHING}\"",
                "BBFILE_COLLECTIONS"
            )
            .is_none()
        );
    }
    #[test]
    fn plans_pin_sibling_layers_and_update_the_whole_source() {
        let repository = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(repository.path())
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-b", "vendor"]);
        git(&["config", "user.name", "Layer test"]);
        git(&["config", "user.email", "test@example.org"]);
        for name in ["one", "two"] {
            let dir = repository.path().join(format!("meta-{name}/conf"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("layer.conf"),
                format!(
                    "BBFILE_COLLECTIONS += \"{name}\"\nLAYERSERIES_COMPAT_{name} = \"wrynose\"\n"
                ),
            )
            .unwrap();
        }
        git(&["add", "."]);
        git(&["commit", "-m", "initial"]);
        let url = repository.path().to_str().unwrap().to_owned();
        let catalog = Catalog {
            release: "wrynose".into(),
            items: vec![
                Item {
                    id: 1,
                    name: "meta-one".into(),
                    summary: String::new(),
                    vcs_url: url.clone(),
                },
                Item {
                    id: 2,
                    name: "meta-two".into(),
                    summary: String::new(),
                    vcs_url: url.clone(),
                },
            ],
            branches: vec![
                Branch {
                    id: 11,
                    layer: 1,
                    actual_branch: "vendor".into(),
                    vcs_subdir: "meta-one".into(),
                    collection: Some("one".into()),
                },
                Branch {
                    id: 12,
                    layer: 2,
                    actual_branch: "vendor".into(),
                    vcs_subdir: "meta-two".into(),
                    collection: Some("two".into()),
                },
            ],
            dependencies: vec![Dependency {
                layerbranch: 11,
                dependency: 2,
                required: true,
            }],
        };
        assert!(
            prepare_add(
                root.path(),
                &catalog,
                &[],
                &BTreeMap::new(),
                "meta-one",
                None,
                &[],
                false,
                &|| false
            )
            .is_err()
        );
        let added = prepare_add(
            root.path(),
            &catalog,
            &[],
            &BTreeMap::new(),
            "meta-one",
            None,
            &[],
            true,
            &|| false,
        )
        .unwrap();
        assert_eq!(added.sources.len(), 1);
        assert_eq!(added.sources[0].layers.len(), 2);
        assert!(!added.needs_bitbake);
        fs::write(repository.path().join("README"), "new revision").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "update"]);
        let updated = prepare_update(
            root.path(),
            &catalog,
            &added.sources,
            &BTreeMap::new(),
            &url,
            true,
            &|| false,
        )
        .unwrap();
        assert_ne!(updated.sources[0].commit, added.sources[0].commit);
        assert_eq!(updated.affected, ["meta-one", "meta-two"]);
        assert_eq!(updated.sources[0].layers, added.sources[0].layers);
    }
}
