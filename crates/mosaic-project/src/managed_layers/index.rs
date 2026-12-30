//! Release-aware OpenEmbedded Layer Index lookup and reviewable Git source plans.

mod catalog;
#[cfg(test)]
mod tests;

use super::{
    ManagedLayer, ManagedSource, bundled_checkout, bundled_path, bundled_url, checkout_branch,
    checkout_path, is_ancestor,
};
use anyhow::{Context, Result, ensure};
use catalog::Item;
pub use catalog::{Candidate, Catalog};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
};

#[derive(Debug, Clone)]
pub struct Plan {
    pub sources: Vec<ManagedSource>,
    pub affected: Vec<String>,
    pub warnings: Vec<String>,
    pub needs_bitbake: bool,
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
    framework: Option<&Path>,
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
        &|_| {},
        cancel,
        framework,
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
    progress: &dyn Fn(String),
    cancel: &dyn Fn() -> bool,
    framework: Option<&Path>,
) -> Result<Plan> {
    super::validate(sources)?;
    let item = catalog
        .items
        .iter()
        .find(|item| item.name == name)
        .context("layer is not in the Layer Index")?;
    let primary_url = item.vcs_url.as_str();
    ensure!(
        bundled_url(primary_url).is_none()
            || branch_override.is_none_or(|branch| branch.trim().is_empty()),
        "framework layer {name} cannot override the Git branch"
    );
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
    // Validate framework dependencies before staging any external repository.
    items.sort_by_key(|item| bundled_url(&item.vcs_url).is_none());
    let total = items.len();
    for (index, item) in items.into_iter().enumerate() {
        let position = index + 1;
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
        let bundled = bundled_url(&item.vcs_url);
        let dir = if item.name == name {
            subdir_override
        } else {
            None
        }
        .filter(|dir| !dir.is_empty())
        .or_else(|| {
            indexed
                .map(|branch| branch.vcs_subdir.as_str())
                .filter(|dir| !dir.is_empty())
        })
        .unwrap_or_else(|| bundled.map_or(".", |_| item.name.as_str()))
        .to_owned();
        ensure!(
            super::valid_subdir(&dir),
            "invalid repository-relative layer directory"
        );
        if let Some(url) = bundled {
            progress(format!(
                "Checking framework layer {} ({position}/{total})…",
                item.name
            ));
            let layer = ManagedLayer {
                name: item.name.clone(),
                subdir: dir,
                variants: scope.to_vec(),
            };
            let bundled = ManagedSource {
                url: url.into(),
                branch: String::new(),
                commit: String::new(),
                layers: vec![layer.clone()],
            };
            let checkout = bundled_path(
                framework.context("Mosaic framework location is required for bundled layers")?,
                &bundled,
            )?;
            let ids = collections(&checkout.join(&layer.subdir))?;
            if ids.iter().any(|id| provided(providers, scope, id)) {
                continue;
            }
            let existing_source = plan.sources.iter_mut().find(|source| source.url == url);
            let prior_layer = existing_source.as_ref().and_then(|source| {
                source
                    .layers
                    .iter()
                    .find(|prior| prior.name == layer.name && prior.subdir == layer.subdir)
            });
            ensure!(
                !providers.iter().any(|(variant, existing)| {
                    (scope.is_empty() || scope.contains(variant))
                        && ids.iter().any(|id| existing.contains(id))
                        && !prior_layer.is_some_and(|prior| super::selected(prior, Some(variant)))
                }),
                "framework layer {} is already enabled in part of the requested scope",
                item.name
            );
            if let Some(source) = existing_source {
                add_layer(source, layer)?;
            } else {
                plan.sources.push(bundled);
            }
            plan.affected.push(item.name.clone());
            continue;
        }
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
                "{} uses the explicitly selected branch {branch}. Consider validating after Apply.",
                item.name
            ));
        }
        if let Some(source) = plan.sources.iter_mut().find(|s| s.url == item.vcs_url) {
            ensure!(
                source.branch == branch,
                "{} already tracks branch {}; one source cannot track two branches",
                item.vcs_url,
                source.branch
            );
            progress(format!("Checking {} ({position}/{total})…", item.name));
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
            add_layer(
                source,
                ManagedLayer {
                    name: item.name.clone(),
                    subdir: dir,
                    variants: scope.to_vec(),
                },
            )?;
        } else {
            let repository = item
                .vcs_url
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .trim_end_matches(".git");
            progress(format!(
                "Fetching {repository} for {} ({position}/{total})…",
                item.name
            ));
            // Updates need ancestry, but adding a source only needs its tip.
            let commit = super::git::stage_branch(root, &item.vcs_url, branch, true, cancel)?;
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
    progress("Validating layer metadata…".into());
    // A branch without an Index mapping may still use the conventional named sublayer.
    for source in plan
        .sources
        .iter_mut()
        .filter(|source| !source.is_bundled())
    {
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
    validate_plan(
        root,
        catalog,
        &mut plan,
        branch_override.is_some(),
        framework,
    )?;
    for source in &plan.sources {
        for layer in source
            .layers
            .iter()
            .filter(|l| plan.affected.contains(&l.name))
        {
            if source.is_bundled() {
                continue;
            }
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

fn add_layer(source: &mut ManagedSource, requested: ManagedLayer) -> Result<()> {
    let bundled = source.is_bundled();
    if let Some(layer) = source
        .layers
        .iter_mut()
        .find(|layer| layer.name == requested.name)
    {
        ensure!(
            !bundled || layer.subdir == requested.subdir,
            "framework layer {} already uses another directory",
            requested.name
        );
        if requested.variants.is_empty() {
            layer.variants.clear();
        } else {
            for variant in requested.variants {
                if !layer.variants.contains(&variant) {
                    layer.variants.push(variant);
                }
            }
        }
    } else {
        source.layers.push(requested);
    }
    Ok(())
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
    framework: Option<&Path>,
) -> Result<Plan> {
    super::validate(sources)?;
    let previous = sources
        .iter()
        .find(|s| s.url == url)
        .context("unknown managed source")?;
    ensure!(
        !previous.is_bundled(),
        "framework repository {url} updates with Mosaic"
    );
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
            plan.warnings.push(format!("{} is no longer in the Layer Index. Consider validating the checked-out metadata after Apply.", layer.name));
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
            framework,
        )?;
        plan.sources = addition.sources;
        plan.affected.extend(addition.affected);
        plan.warnings.extend(addition.warnings);
        plan.needs_bitbake |= addition.needs_bitbake;
    }
    validate_plan(root, catalog, &mut plan, true, framework)?;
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
    framework: Option<&Path>,
) -> Result<()> {
    super::validate(&plan.sources)?;
    super::validate_scopes(root, &plan.sources)?;
    for source in &plan.sources {
        for layer in &source.layers {
            if !plan.affected.contains(&layer.name) {
                continue;
            }
            let checkout = if source.is_bundled() {
                bundled_checkout(
                    framework
                        .context("Mosaic framework location is required for bundled layers")?,
                    source,
                )?
            } else {
                checkout_path(root, &source.url, &source.commit)
            };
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
                            !source.is_bundled(),
                            "framework layer {} does not declare compatibility with {}",
                            layer.name,
                            catalog.release
                        );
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
