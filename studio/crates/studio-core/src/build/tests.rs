use super::*;

#[cfg(test)]
mod format_tests {
    use super::*;

    #[test]
    fn diagnostics_explain_missing_providers_and_keep_original() {
        let found = diagnostics("note: processing\nERROR: Nothing PROVIDES 'widget'\n");
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("Nothing PROVIDES"));
        assert!(found[0].explanation.is_some());
        assert_eq!(found[0].origin, "Unknown");
    }

    #[test]
    fn outputs_are_scoped_by_variant_profile_and_kind() {
        let selection = Selection {
            variant: Some("small".into()),
            profile: Profile::Prod,
            targets: vec![],
        };
        let paths = artifacts(
            Path::new("/project"),
            &selection,
            BuildAction::ImageAndSdk,
            &["qemu".into()],
        );
        assert_eq!(
            paths,
            [
                PathBuf::from("/project/build/artifacts/variants/small/qemu/prod"),
                PathBuf::from("/project/build/artifacts/variants/small/qemu/prod-sdk"),
            ]
        );
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::Template;
    use std::{
        fs,
        sync::mpsc,
        time::{Duration, Instant},
    };

    fn settle(core: &mut Core) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            core.drain();
            if !core.state.busy && core.state.task.is_none() {
                return;
            }
            assert!(Instant::now() < deadline, "worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn successful(
        _: i64,
        options: &BuildOptions,
        action: BuildAction,
        _: &CancellationToken,
        emit: &mut dyn FnMut(BuildEvent),
    ) -> Result<()> {
        emit(BuildEvent::Progress {
            phase: "Building".into(),
            percent: Some(50),
        });
        emit(BuildEvent::Log {
            line: "Build complete".into(),
            stderr: false,
        });
        let targets = vec!["qemu".to_owned()];
        for path in artifacts(&options.project, &options.selection, action, &targets) {
            fs::create_dir_all(&path)?;
            fs::write(path.join("output"), "complete")?;
        }
        Ok(())
    }

    #[test]
    fn simulated_builds_reopen_with_owned_outputs_and_retained_logs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let db = temp.path().join("studio.sqlite");
        let mut core = Core::with_store_path(db.clone(), || {}).unwrap();
        settle(&mut core);
        core.create_project(root.clone(), "Example".into(), Template::HelloWorld);
        settle(&mut core);
        core.set_build_settings(BuildSettings {
            log_limit: 3,
            mirrors: mosaic_build::BuildMirrors {
                sstate: vec![" https://cache.example.com/sstate ".into(), "".into()],
                ..Default::default()
            },
            ..Default::default()
        });
        settle(&mut core);
        assert!(
            core.preview_build_command(BuildAction::Image)
                .unwrap()
                .contains("--sstate-mirror 'https://cache.example.com/sstate'")
        );

        core.start_build(Command::BuildImage, successful);
        settle(&mut core);
        let first = core.state.build.history[0].id;
        assert_eq!(core.state.build.history[0].status, BuildStatus::Success);
        assert_eq!(core.state.build.history[0].artifacts.len(), 1);

        core.start_build(Command::BuildImage, successful);
        settle(&mut core);
        let second = core.state.build.history[0].id;
        assert!(core.state.build.history[1].artifacts.is_empty());

        core.start_build(Command::BuildImage, |_, _, _, _, emit| {
            emit(BuildEvent::Log {
                line: "ERROR: Nothing PROVIDES 'missing'".into(),
                stderr: true,
            });
            anyhow::bail!("build failed")
        });
        settle(&mut core);
        assert_eq!(core.state.build.history[0].status, BuildStatus::Failed);
        assert!(core.state.build.diagnostics[0].explanation.is_some());
        assert_eq!(core.state.build.history[1].id, second);
        assert_eq!(core.state.build.history[1].artifacts.len(), 1);

        let (started, started_rx) = mpsc::channel();
        core.start_build(Command::BuildImage, move |_, _, _, token, _| {
            started.send(()).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !token.is_cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            anyhow::bail!("cancelled")
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(core.build_close_confirmation());
        assert!(!core.request_shutdown());
        assert!(!core.availability(Command::BuildImage).is_enabled());
        assert!(!core.availability(Command::SaveFile).is_enabled());
        core.execute(Command::CancelBuild);
        assert!(core.state.build.active.as_ref().unwrap().cancelling);
        settle(&mut core);
        assert_eq!(core.state.build.history[0].status, BuildStatus::Cancelled);
        assert!(
            core.state
                .build
                .history
                .iter()
                .find(|record| record.id == second)
                .unwrap()
                .artifacts[0]
                .join("output")
                .is_file()
        );
        assert!(!core.request_shutdown());
        settle(&mut core);
        assert!(core.request_shutdown());
        drop(core);

        let mut reopened = Core::with_store_path(db, || {}).unwrap();
        settle(&mut reopened);
        reopened.open_recent(root.join("mosaic-project.json"));
        settle(&mut reopened);
        assert_eq!(reopened.state.build.history.len(), 4);
        assert_eq!(reopened.state.build.settings.log_limit, 3);
        assert_eq!(
            reopened.state.build.settings.mirrors.sstate,
            ["https://cache.example.com/sstate"]
        );
        assert!(
            reopened
                .state
                .build
                .history
                .iter()
                .find(|record| record.id == first)
                .unwrap()
                .artifacts
                .is_empty()
        );
        reopened.open_build_log(second);
        let deadline = Instant::now() + Duration::from_secs(5);
        while reopened.state.build.selected_log != Some(second) {
            reopened.drain();
            assert!(Instant::now() < deadline, "log was not loaded");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(reopened.state.build.log.contains("Build complete"));
        assert!(reopened.store.open().unwrap().read_log(first).is_err());
    }

    #[test]
    fn clearing_build_logs_preserves_history_artifacts_and_other_projects() {
        let temp = tempfile::tempdir().unwrap();
        let mut core = Core::with_store_path(temp.path().join("studio.sqlite"), || {}).unwrap();
        settle(&mut core);

        let other = temp.path().join("other");
        core.create_project(other, "Other".into(), Template::HelloWorld);
        settle(&mut core);
        core.start_build(Command::BuildImage, successful);
        settle(&mut core);
        let other_id = core.state.build.history[0].id;
        core.execute(Command::CloseProject);
        settle(&mut core);

        let project = temp.path().join("project");
        core.create_project(project.clone(), "Example".into(), Template::HelloWorld);
        settle(&mut core);
        core.start_build(Command::BuildImage, successful);
        assert!(!core.availability(Command::ClearBuildLogs).is_enabled());
        settle(&mut core);
        core.start_build(Command::BuildImage, successful);
        settle(&mut core);
        let mut expected = core.state.build.history.clone();
        assert!(expected.iter().all(|record| record.has_log));

        // An earlier read of a deleted log must not restore it to the UI.
        core.open_build_log(expected[1].id);
        core.execute(Command::ClearBuildLogs);
        settle(&mut core);
        assert_eq!(core.state.error, None);
        assert!(core.state.build.log.is_empty());
        assert!(core.state.build.diagnostics.is_empty());
        assert_eq!(core.state.build.selected_log, None);
        assert!(!core.availability(Command::ClearBuildLogs).is_enabled());

        let store = core.store.open().unwrap();
        for record in &mut expected {
            assert!(!store.log_path(record.id).unwrap().exists());
            record.has_log = false;
        }
        assert_eq!(core.state.build.history, expected);
        assert!(expected[0].artifacts[0].join("output").is_file());
        assert!(store.read_log(other_id).unwrap().contains("Build complete"));

        core.execute(Command::CloseProject);
        settle(&mut core);
        core.open_recent(project.join("mosaic-project.json"));
        settle(&mut core);
        assert_eq!(core.state.build.history, expected);

        core.start_build(Command::BuildImage, successful);
        settle(&mut core);
        assert!(core.state.build.history[0].has_log);
        assert!(core.availability(Command::ClearBuildLogs).is_enabled());
    }

    #[test]
    fn publication_wins_late_cancellation() {
        let temp = tempfile::tempdir().unwrap();
        let mut core = Core::with_store_path(temp.path().join("studio.sqlite"), || {}).unwrap();
        settle(&mut core);
        core.create_project(
            temp.path().join("project"),
            "Example".into(),
            Template::HelloWorld,
        );
        settle(&mut core);
        core.start_build(Command::BuildImage, |id, options, action, token, emit| {
            successful(id, options, action, token, emit)?;
            token.cancel();
            Ok(())
        });
        settle(&mut core);
        assert_eq!(core.state.build.history[0].status, BuildStatus::Success);
        assert_eq!(core.state.build.history[0].artifacts.len(), 1);
    }
    #[test]
    fn long_logs_preserve_late_errors_and_search_after_reopening() {
        let temp = tempfile::tempdir().unwrap();
        let db = temp.path().join("studio.sqlite");
        let root = temp.path().join("project");
        let mut core = Core::with_store_path(db.clone(), || {}).unwrap();
        settle(&mut core);
        core.create_project(root.clone(), "Example".into(), Template::HelloWorld);
        settle(&mut core);
        core.start_build(Command::BuildImage, |_, _, _, _, emit| {
            let routine = "x".repeat(1024);
            for _ in 0..9000 {
                emit(BuildEvent::Log {
                    line: routine.clone(),
                    stderr: false,
                });
            }
            emit(BuildEvent::Log {
                line: "ERROR: Nothing PROVIDES 'late-recipe'".into(),
                stderr: true,
            });
            anyhow::bail!("failed")
        });
        settle(&mut core);
        assert!(core.state.build.log.len() <= log::MAX_LOG_BYTES);
        assert!(core.state.build.log.contains("Middle log lines omitted"));
        assert!(core.state.build.log.contains("late-recipe"));
        assert!(
            core.state
                .build
                .diagnostics
                .iter()
                .any(|d| d.explanation.is_some())
        );
        let id = core.state.build.history[0].id;
        drop(core);

        let mut reopened = Core::with_store_path(db, || {}).unwrap();
        settle(&mut reopened);
        reopened.open_recent(root.join("mosaic-project.json"));
        settle(&mut reopened);
        reopened.open_build_log(id);
        let deadline = Instant::now() + Duration::from_secs(5);
        while reopened.state.build.selected_log != Some(id) {
            reopened.drain();
            assert!(Instant::now() < deadline, "log was not loaded");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(reopened.state.build.log.contains("late-recipe"));
        assert!(
            reopened
                .state
                .build
                .diagnostics
                .iter()
                .any(|d| d.message.contains("late-recipe"))
        );
    }

    #[test]
    fn validation_uses_workspace_selection_and_configuration_sanitizes_it() {
        let temp = tempfile::tempdir().unwrap();
        let mut core = Core::with_store_path(temp.path().join("studio.sqlite"), || {}).unwrap();
        settle(&mut core);
        core.create_project(
            temp.path().join("project"),
            "Example".into(),
            Template::HelloWorld,
        );
        settle(&mut core);
        core.workspace_mut().unwrap().variant = Some("missing".into());
        assert_eq!(core.execute(Command::ValidateProject), None);
        let deadline = Instant::now() + Duration::from_secs(5);
        while core.state.task.is_some() {
            core.drain();
            assert!(Instant::now() < deadline, "validation did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            core.state.result,
            Some(crate::ValidationResult::Failed { .. })
        ));
        core.workspace_mut().unwrap().targets = vec!["qemu".into(), "stale".into()];
        let expected = core.state.project.as_ref().unwrap().project_text.clone();
        let mut json: serde_json::Value = serde_json::from_str(&expected).unwrap();
        json["name"] = "Changed".into();
        core.change_configuration(crate::ConfigurationChange::SaveProject {
            expected,
            json: serde_json::to_string_pretty(&json).unwrap(),
        });
        settle(&mut core);
        let workspace = &core.state.project.as_ref().unwrap().workspace;
        assert_eq!(workspace.variant, None);
        assert_eq!(workspace.targets, ["qemu"]);
    }
}
