use std::{fs, path::Path};

use mosaic_project::{
    Selection, Template, create, open_with_manifests,
    operations::{BundleTemplate, ServiceTemplate, add_service, create_bundle},
};

#[test]
fn generated_templates_render_expected_recipes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    create(&root, Some("Example"), Template::Empty).unwrap();
    create_bundle(&root, "widgets", BundleTemplate::Widgets).unwrap();
    create_bundle(&root, "quick", BundleTemplate::Quick).unwrap();
    for (id, template) in [
        ("rust", ServiceTemplate::Rust),
        ("cpp", ServiceTemplate::Cpp),
        ("qt", ServiceTemplate::QtCore),
        ("python", ServiceTemplate::Python),
    ] {
        let unit = temp.path().join(format!("{id}.service"));
        fs::write(&unit, format!("[Service]\nExecStart=/usr/bin/{id}\n")).unwrap();
        add_service(&root, "widgets", id, template, &unit).unwrap();
    }
    let (_, manifests) = open_with_manifests(&root, &Selection::default()).unwrap();
    let layer = temp.path().join("layer");
    mosaic_yocto::generate_layers(&manifests, &layer, Path::new("/shell/rust")).unwrap();
    let recipe = |kind: &str, name: &str| {
        fs::read_to_string(layer.join(format!("recipes-{kind}/{name}/{name}_0.1.0.bb"))).unwrap()
    };
    let widgets = recipe("apps", "mosaic-app-widgets");
    assert!(widgets.contains("DEPENDS += \"qtbase\""));
    assert!(widgets.contains("-DMOSAIC_APP_EXECUTABLE=widgets"));
    let quick = recipe("apps", "mosaic-app-quick");
    assert!(quick.contains("DEPENDS += \"qtbase qtdeclarative qtdeclarative-native\""));
    assert!(quick.contains("qtdeclarative-qmlplugins"));
    assert!(
        recipe("services", "mosaic-service-widgets-rust")
            .contains("inherit cargo pkgconfig systemd")
    );
    assert!(
        recipe("services", "mosaic-service-widgets-cpp")
            .contains("inherit cmake pkgconfig systemd")
    );
    let qt = recipe("services", "mosaic-service-widgets-qt");
    assert!(qt.contains("inherit qt6-cmake pkgconfig systemd"));
    assert!(qt.contains("DEPENDS += \"qtbase\""));
    let python = recipe("services", "mosaic-service-widgets-python");
    assert!(python.contains("inherit python_setuptools_build_meta pkgconfig systemd"));
    assert!(python.contains("RDEPENDS:${PN} += \"python3-core\""));
}
