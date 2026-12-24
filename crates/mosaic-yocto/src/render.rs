use std::{
    collections::BTreeSet,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use mosaic_manifest::{Manifest, Service};
use sha2::{Digest, Sha256};

fn recipe_path<'a>(
    manifest: &Manifest,
    field: &str,
    path: &'a Path,
    unit: bool,
) -> Result<&'a str> {
    let value = if path.as_os_str().is_empty() {
        Some(".")
    } else {
        path.to_str()
    };
    match value {
        Some(value)
            if value.bytes().all(|c| {
                c.is_ascii_alphanumeric() || b"_./+-".contains(&c) || (unit && b"@:".contains(&c))
            }) =>
        {
            Ok(value)
        }
        _ => bail!(
            "{}: {field}: cannot serialize path in BitBake (use ASCII letters, digits, underscores, dots, slashes, + or -)",
            manifest.manifest_path().display()
        ),
    }
}

fn checksum(manifest: &Manifest) -> Result<String> {
    if manifest.license().contains(['\\', '"', '$']) {
        bail!(
            "{}: license: cannot serialize quotes, backslashes or dollar signs in a BitBake literal",
            manifest.manifest_path().display()
        );
    }
    let path = manifest.license_file();
    let content = fs::read(path).with_context(|| format!("reading license {}", path.display()))?;
    // Yocto LIC_FILES_CHKSUM expects an MD5 digest of the license file.
    Ok(format!("{:x}", md5::compute(content)))
}

// Match json.dumps(..., ensure_ascii=True) for strings, and protect dollars
// before placing the JSON inside a Python string literal in BitBake.
fn json_string(value: &str) -> String {
    let mut result = String::new();
    for ch in serde_json::to_string(value)
        .expect("strings serialize")
        .chars()
    {
        match ch {
            '$' => result.push_str(r"\u0024"),
            '\u{7f}'..='\u{10ffff}' => {
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    write!(result, "\\u{unit:04x}").unwrap();
                }
            }
            _ => result.push(ch),
        }
    }
    result
}

fn python_ascii_literal(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::from(quote);
    for ch in value.chars() {
        if ch == '\\' || ch == quote {
            result.push('\\');
        }
        result.push(ch);
    }
    result.push(quote);
    result
}

fn bundle(manifest: &Manifest) -> &Path {
    manifest
        .manifest_path()
        .parent()
        .expect("validated manifest has a bundle")
}

pub(super) fn application(manifest: &Manifest) -> Result<(PathBuf, String)> {
    let bundle = bundle(manifest);
    let bundle_path = recipe_path(manifest, "bundle", bundle, false)?;
    let source = recipe_path(
        manifest,
        "app.source_dir",
        manifest
            .application()
            .context("bundle has no application")?
            .source_dir()
            .strip_prefix(bundle)?,
        false,
    )?;
    let license_file = recipe_path(
        manifest,
        "license_file",
        manifest.license_file().strip_prefix(bundle)?,
        false,
    )?;
    let checksum = checksum(manifest)?;
    let id = manifest.id();
    let license = manifest.license();
    let version = manifest.version();
    let app = manifest
        .application()
        .context("bundle has no application")?;
    let executable = app.executable();
    let bundle_name = bundle_path.rsplit('/').next().unwrap();
    let unpacked_bundle = format!("${{UNPACKDIR}}/{bundle_name}");
    let search_path = bundle.parent().unwrap().to_str().unwrap();

    let mut build = BTreeSet::from(["qtbase"]);
    let mut runtime = BTreeSet::from(["qtbase-plugins".to_owned()]);
    if app.ui_toolkit().as_str() == "quick" {
        build.extend(["qtdeclarative", "qtdeclarative-native"]);
        runtime.insert("qtdeclarative-qmlplugins".to_owned());
    }
    build.extend(app.build_dependencies().iter().map(String::as_str));
    runtime.extend(app.runtime_dependencies().iter().cloned());
    runtime.extend(
        manifest
            .services()
            .iter()
            .map(|service| service_package(manifest, service)),
    );
    runtime.extend(
        manifest
            .service_refs()
            .iter()
            .map(|r| format!("mosaic-service-{}-{}", r.bundle(), r.service())),
    );
    let build_dependencies = build.into_iter().collect::<Vec<_>>().join(" ");
    let runtime_dependencies = runtime.into_iter().collect::<Vec<_>>().join(" ");

    let arguments = app
        .arguments()
        .iter()
        .map(|arg| json_string(arg))
        .collect::<Vec<_>>()
        .join(", ");
    let serialized = python_ascii_literal(&format!(
        concat!(
            r#"{{"id": {id}, "name": {{"en": {name}}}, "version": {version}, "#,
            r#""applications": [{{"id": {id}, "code": {code}, "runtime": "native", "#,
            r#""runtimeParameters": {{"arguments": [{arguments}]}}, "supportsApplicationInterface": false}}]}}"#,
        ),
        id = json_string(id),
        name = json_string(manifest.name()),
        version = json_string(version),
        code = json_string(executable),
        arguments = arguments,
    ));

    let package = app_package(manifest);
    let recipe = format!(
        include_str!("application.in"),
        id = id,
        license = license,
        unpacked_bundle = unpacked_bundle,
        license_file = license_file,
        checksum = checksum,
        search_path = search_path,
        bundle_name = bundle_name,
        source = source,
        build_dependencies = build_dependencies,
        runtime_dependencies = runtime_dependencies,
        executable = executable,
        serialized = serialized
    );
    Ok((
        format!("recipes-apps/{package}/{package}_{version}.bb").into(),
        recipe,
    ))
}

pub(super) fn service(
    manifest: &Manifest,
    service: &Service,
    rust_clients_dir: &Path,
) -> Result<(PathBuf, String)> {
    let bundle = bundle(manifest);
    let bundle_path = recipe_path(manifest, "bundle", bundle, false)?;
    let service_id = service.id();
    let field = format!("services[{service_id}]");
    let source = recipe_path(
        manifest,
        &format!("{field}.source_dir"),
        service.source_dir().strip_prefix(bundle)?,
        false,
    )?;
    let license_file = recipe_path(
        manifest,
        "license_file",
        manifest.license_file().strip_prefix(bundle)?,
        false,
    )?;
    let checksum = checksum(manifest)?;

    let mut units = service.unit().iter().collect::<Vec<_>>();
    units.sort_by_key(|unit| unit.file_name());

    let id = manifest.id();
    let license = manifest.license();
    let version = manifest.version();
    let package = service_package(manifest, service);
    let rust_notifications = service.build_system().as_str() == "cargo" && service.notifications();
    let bundle_name = bundle_path.rsplit('/').next().unwrap();
    let unpack_subdir = if rust_notifications { "apps/" } else { "" };
    let unpacked_bundle = format!("${{UNPACKDIR}}/{unpack_subdir}{bundle_name}");
    let mut search_paths = format!("{}:", bundle.parent().unwrap().display());
    let mut source_uri = format!("file://{bundle_name};unpack=0");
    if rust_notifications {
        let rust_clients_dir = recipe_path(
            manifest,
            "Rust notification clients directory",
            rust_clients_dir,
            false,
        )?;
        write!(search_paths, "{rust_clients_dir}:").unwrap();
        source_uri.push_str(";subdir=apps file://mosaic-notifications;unpack=0;subdir=shell/rust");
    }
    let build_class = if service.qt() {
        "qt6-cmake"
    } else if service.build_system() == mosaic_manifest::BuildSystem::Python {
        "python_setuptools_build_meta"
    } else {
        service.build_system().as_str()
    };
    let user_class = if service.notifications() {
        " useradd"
    } else {
        ""
    };
    let mut recipe = format!(
        include_str!("service.in"),
        id = id,
        service_id = service_id,
        license = license,
        unpacked_bundle = unpacked_bundle,
        license_file = license_file,
        checksum = checksum,
        search_paths = search_paths,
        source_uri = source_uri,
        source = source,
        build_class = build_class,
        user_class = user_class
    );

    if !service.crates().is_empty() {
        let uris = service
            .crates()
            .iter()
            .map(|krate| format!("crate://crates.io/{}/{}", krate.name(), krate.version()))
            .collect::<Vec<_>>();
        writeln!(recipe, "\nSRC_URI += \"{}\"", uris.join(" ")).unwrap();
        for krate in service.crates() {
            writeln!(
                recipe,
                "SRC_URI[{}-{}.sha256sum] = \"{}\"",
                krate.name(),
                krate.version(),
                krate.checksum()
            )
            .unwrap();
        }
    }

    let mut build = service
        .build_dependencies()
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut runtime = service
        .runtime_dependencies()
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if service.qt() {
        build.insert("qtbase");
        if service.notifications() {
            build.insert("shell");
        }
    }
    if service.build_system() == mosaic_manifest::BuildSystem::Python {
        runtime.insert("python3-core");
    }
    let username = service.notifications().then(|| {
        runtime.insert("shell");
        let account_id = format!("{:x}", Sha256::digest(package.as_bytes()));
        let username = format!("mosaic-notify-{}", &account_id[..16]);
        recipe.push_str(&format!(r#"
USERADD_PACKAGES = "${{PN}}"
USERADD_DEPENDS = "shell"
USERADD_PARAM:${{PN}} = "--system --user-group --groups mosaic-notifications --no-create-home --shell ${{base_sbindir}}/nologin {username}"
"#));
        username
    });

    for (variable, dependencies) in [("DEPENDS", build), ("RDEPENDS:${PN}", runtime)] {
        if !dependencies.is_empty() {
            writeln!(
                recipe,
                "\n{variable} += \"{}\"",
                dependencies.into_iter().collect::<Vec<_>>().join(" ")
            )
            .unwrap();
        }
    }

    recipe.push_str("\ndo_install:append() {\n    install -d \"${D}${systemd_system_unitdir}\"\n");
    let mut installed_files = Vec::new();
    let mut unit_names = Vec::new();
    for unit in units {
        let path = recipe_path(
            manifest,
            &format!("{field}.unit"),
            unit.strip_prefix(bundle)?,
            true,
        )?;
        let name = path.rsplit('/').next().unwrap();
        unit_names.push(name);
        let install_path = format!("${{systemd_system_unitdir}}/{name}");
        writeln!(
            recipe,
            "    install -m 0644 \"{unpacked_bundle}/{path}\" \"${{D}}{install_path}\""
        )
        .unwrap();
        if let Some(username) = &username
            && unit.extension().is_some_and(|ext| ext == "service")
        {
            let dropin = format!("{install_path}.d/mosaic-notifications.conf");
            recipe.push_str(&format!(
                r#"    install -d "${{D}}{install_path}.d"
    printf '%s\n' '[Service]' 'User={username}' > "${{D}}{dropin}"
    chmod 0644 "${{D}}{dropin}"
"#
            ));
            installed_files.push(install_path);
            installed_files.push(dropin);
        } else {
            installed_files.push(install_path);
        }
    }
    writeln!(
        recipe,
        "}}\n\nSYSTEMD_SERVICE:${{PN}} = \"{}\"",
        unit_names.join(" ")
    )
    .unwrap();
    recipe.push_str("SYSTEMD_AUTO_ENABLE:${PN} = \"enable\"\n");
    writeln!(recipe, "FILES:${{PN}} += \"{}\"", installed_files.join(" ")).unwrap();

    Ok((
        format!("recipes-services/{package}/{package}_{version}.bb").into(),
        recipe,
    ))
}

pub(super) fn app_package(manifest: &Manifest) -> String {
    format!("mosaic-app-{}", manifest.id())
}

pub(super) fn service_package(manifest: &Manifest, service: &Service) -> String {
    format!("mosaic-service-{}-{}", manifest.id(), service.id())
}

pub(super) fn config(enabled_manifests: &[&Manifest], needs_notifications: bool) -> String {
    let packages = |prod| {
        enabled_manifests
            .iter()
            .filter(|manifest| manifest.include_in_prod() == prod)
            .flat_map(|manifest| {
                let mut packages = Vec::new();
                if manifest.application().is_some() {
                    packages.push(app_package(manifest));
                } else {
                    packages.extend(
                        manifest
                            .services()
                            .iter()
                            .map(|s| service_package(manifest, s)),
                    );
                    packages.extend(
                        manifest
                            .service_refs()
                            .iter()
                            .map(|r| format!("mosaic-service-{}-{}", r.bundle(), r.service())),
                    );
                }
                packages
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let shell_layer = if needs_notifications { " mosaic" } else { "" };
    format!(
        include_str!("layer.conf.in"),
        shell_layer = shell_layer,
        common_packages = packages(true),
        dev_only_packages = packages(false)
    )
}
