use super::*;
use crate::remote::input_manifest;
use mosaic_project::Selection;
use std::cell::Cell;

fn request(number: u32, action: RemoteAction) -> JobRequest {
    JobRequest {
        id: JobId {
            project: "1".repeat(32),
            job: format!("{number:032x}"),
        },
        action,
        selection: Selection::default(),
        jobs: None,
        mirrors: Default::default(),
    }
}

fn input(project: &Project, request: &JobRequest, source: &Path) -> PathBuf {
    let response = project
        .prepare(request.clone(), input_manifest(source).unwrap(), None)
        .unwrap();
    let Response::Prepared { path } = response else {
        panic!("expected prepared response");
    };
    PathBuf::from(path)
}

#[test]
fn verify_before_promotion_and_keep_workspace_stable_across_jobs() {
    let server = tempfile::tempdir().unwrap();
    let root = server.path().canonicalize().unwrap();
    let first = request(1, RemoteAction::Image);
    let project = Project::open(&root, &first.id.project).unwrap();
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("input"), "original").unwrap();
    fs::write(source.path().join("deleted"), "remove later").unwrap();
    let upload = input(&project, &first, source.path());
    fs::write(upload.join("input"), "incorrect").unwrap();
    let job = project.job(&first.id, false).unwrap();
    assert!(
        project
            .submit(&job, |_| panic!("unverified inputs reached launch"))
            .is_err()
    );
    assert!(!project.workspace.exists());
    assert!(job.state().unwrap().is_none());
    fs::copy(source.path().join("input"), upload.join("input")).unwrap();
    fs::copy(source.path().join("deleted"), upload.join("deleted")).unwrap();

    let launches = Cell::new(0);
    let launch = |_: &Job| {
        launches.set(launches.get() + 1);
        Ok(())
    };
    project.submit(&job, launch).unwrap();
    assert_eq!(launches.get(), 1);
    project
        .submit(&job, |_| panic!("started the same job twice"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(project.workspace.join("input")).unwrap(),
        "original"
    );
    job.set_state(JobState::Success, None).unwrap();
    fs::create_dir(project.workspace.join(".mosaic")).unwrap();
    fs::write(project.workspace.join(".mosaic/cache"), "pin").unwrap();

    let second = request(2, RemoteAction::Image);
    fs::remove_file(source.path().join("deleted")).unwrap();
    fs::write(source.path().join("input"), "modified").unwrap();
    let upload = input(&project, &second, source.path());
    assert_eq!(
        fs::read_to_string(upload.join("input")).unwrap(),
        "original"
    );
    assert!(!upload.join("deleted").exists());
    fs::copy(source.path().join("input"), upload.join("input")).unwrap();
    let job = project.job(&second.id, false).unwrap();
    project.submit(&job, |_| Ok(())).unwrap();
    assert_eq!(
        fs::read_to_string(project.workspace.join("input")).unwrap(),
        "modified"
    );
    assert!(!project.workspace.join("deleted").exists());
    assert_eq!(
        fs::read_to_string(project.workspace.join(".mosaic/cache")).unwrap(),
        "pin"
    );
}

#[test]
fn reconciliation_checks_worker_and_containers_and_persists_cancellation() {
    let server = tempfile::tempdir().unwrap();
    let id = request(3, RemoteAction::Image).id;
    let project = Project::open(server.path(), &id.project).unwrap();
    let job = project.job(&id, true).unwrap();
    job.set_state(JobState::Running, None).unwrap();
    let worker = storage::try_lock(&job.worker_lock_path()).unwrap().unwrap();
    reconcile_with(&job, 1, || panic!("leased worker is live"), |_| panic!()).unwrap();
    assert_eq!(read::<u8>(&job.cancel_path()).unwrap(), Some(1));
    assert_eq!(job.submitted().unwrap().state, JobState::Running);
    drop(worker);
    reconcile_with(&job, 0, || Ok(true), |_| panic!("systemd worker is live")).unwrap();
    reconcile_with(
        &job,
        0,
        || Ok(false),
        |cancel| {
            assert_eq!(cancel, 0);
            Ok(true)
        },
    )
    .unwrap();
    assert_eq!(job.submitted().unwrap().state, JobState::Running);
    reconcile_with(
        &job,
        2,
        || Ok(false),
        |cancel| {
            assert_eq!(cancel, 2);
            Ok(false)
        },
    )
    .unwrap();
    assert_eq!(read::<u8>(&job.cancel_path()).unwrap(), Some(2));
    assert_eq!(job.submitted().unwrap().state, JobState::Cancelled);

    let id = request(4, RemoteAction::Image).id;
    let job = project.job(&id, true).unwrap();
    job.set_state(JobState::Queued, None).unwrap();
    reconcile_with(&job, 0, || Ok(false), |_| Ok(false)).unwrap();
    assert_eq!(job.submitted().unwrap().state, JobState::Interrupted);
    reconcile_with(&job, 1, || panic!("terminal state"), |_| panic!()).unwrap();
    assert!(matches!(
        Events::new(&job).page(0).unwrap().0.as_slice(),
        [BuildEvent::Failed { .. }]
    ));
}

#[test]
fn event_pages_resume_without_replay_and_report_retention_gap() {
    let server = tempfile::tempdir().unwrap();
    let id = request(5, RemoteAction::Image).id;
    let project = Project::open(server.path(), &id.project).unwrap();
    let job = project.job(&id, true).unwrap();
    let events = Events::new(&job);
    for sequence in 0..1030 {
        events
            .append(BuildEvent::Log {
                line: sequence.to_string(),
                stderr: false,
            })
            .unwrap();
    }
    let (page, cursor) = Events::new(&job).page(0).unwrap();
    assert!(matches!(&page[0], BuildEvent::Log { line, stderr: true } if line.contains("128")));
    assert!(matches!(&page[1], BuildEvent::Log { line, stderr: false } if line == "128"));
    assert_eq!(cursor, 255);
    let (page, cursor) = Events::new(&job).page(cursor).unwrap();
    assert!(matches!(&page[0], BuildEvent::Log { line, stderr: false } if line == "255"));
    assert_eq!(cursor, 383);
    assert_eq!(Events::new(&job).page(1030).unwrap().0.len(), 0);
    assert!(Events::new(&job).page(1031).is_err());
}

#[test]
fn retained_artifacts_match_download_layout_and_survive_workspace_changes() {
    let server = tempfile::tempdir().unwrap();
    let request = request(6, RemoteAction::ImageAndSdk);
    let project = Project::open(server.path(), &request.id.project).unwrap();
    let job = project.job(&request.id, true).unwrap();
    write(
        &job.directory.join("request.json"),
        &Prepared {
            request: request.clone(),
            inputs: InputManifest {
                entries: Vec::new(),
            },
            candidate: None,
        },
    )
    .unwrap();
    let target = project.workspace.join("build/artifacts/base/qemu");
    fs::create_dir_all(target.join("dev")).unwrap();
    fs::create_dir_all(target.join("dev-sdk")).unwrap();
    fs::write(target.join("dev/image.wic"), "image").unwrap();
    fs::write(target.join("dev-sdk/sdk.sh"), "sdk").unwrap();
    retain_artifacts(
        &job,
        &project.workspace,
        &request,
        BuildKind::ImageAndSdk,
        vec!["qemu".into()],
        &CancellationToken::default(),
    )
    .unwrap();
    job.set_state(JobState::Success, None).unwrap();
    fs::remove_dir_all(&project.workspace).unwrap();
    let Response::Artifacts {
        path,
        manifest,
        targets,
        ..
    } = job.artifacts().unwrap()
    else {
        panic!("expected artifacts response");
    };
    assert_eq!(targets, ["qemu"]);
    assert_eq!(
        manifest
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        ["qemu/image.wic", "qemu/sdk/sdk.sh"]
    );
    assert_eq!(
        fs::read_to_string(Path::new(&path).join("qemu/image.wic")).unwrap(),
        "image"
    );
}

#[test]
fn validation_uses_a_candidate_workspace_and_rejects_request_mismatch() {
    let server = tempfile::tempdir().unwrap();
    let mut request = request(7, RemoteAction::ValidateLayers);
    request
        .mirrors
        .sstate
        .push("https://cache.example.com/sstate".into());
    let project = Project::open(server.path(), &request.id.project).unwrap();
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("input"), "validation input").unwrap();
    let manifest = input_manifest(source.path()).unwrap();
    assert!(
        project
            .prepare(request.clone(), manifest.clone(), None)
            .is_err()
    );
    let response = project
        .prepare(request.clone(), manifest.clone(), Some(Vec::new()))
        .unwrap();
    let Response::Prepared { path } = response else {
        panic!("expected prepared response");
    };
    fs::copy(source.path().join("input"), Path::new(&path).join("input")).unwrap();

    let mut changed = request.clone();
    changed.mirrors.sstate.clear();
    assert!(
        project
            .prepare(changed, manifest, Some(Vec::new()))
            .is_err()
    );
    let job = project.job(&request.id, false).unwrap();
    project.submit(&job, |_| Ok(())).unwrap();
    assert!(!project.workspace.exists());
    assert_eq!(
        fs::read_to_string(job.directory.join("validation/input")).unwrap(),
        "validation input"
    );
    assert_eq!(job.prepared().unwrap().candidate, Some(Vec::new()));
    assert_eq!(job.prepared().unwrap().request.mirrors, request.mirrors);
}

#[test]
fn fake_worker_observes_persisted_force_and_blocks_concurrent_submission() {
    let server = tempfile::tempdir().unwrap();
    let first = request(8, RemoteAction::CleanProject);
    let project = Project::open(server.path(), &first.id.project).unwrap();
    let source = tempfile::tempdir().unwrap();
    let _upload = input(&project, &first, source.path());
    let job = project.job(&first.id, false).unwrap();
    project.submit(&job, |_| Ok(())).unwrap();

    let second = request(9, RemoteAction::Image);
    let _upload = input(&project, &second, source.path());
    let other = project.job(&second.id, false).unwrap();
    let (started, running) = mpsc::channel();
    thread::scope(|scope| {
        let worker = scope.spawn(|| {
            run_job(&project, &job, |_, _, cancel, emit| {
                emit(BuildEvent::Progress {
                    phase: "fake work".into(),
                    percent: None,
                });
                started.send(()).unwrap();
                let until = std::time::Instant::now() + Duration::from_secs(2);
                while !cancel.forced() && std::time::Instant::now() < until {
                    thread::sleep(Duration::from_millis(5));
                }
                assert!(cancel.forced(), "worker did not observe cancellation");
                Err(crate::process::Cancelled.into())
            })
        });
        running.recv_timeout(Duration::from_secs(1)).unwrap();
        let (events, cursor) = Events::new(&job).page(0).unwrap();
        assert!(matches!(events.as_slice(), [BuildEvent::Progress { .. }]));
        assert_eq!(job.submitted().unwrap().state, JobState::Running);
        let error = project
            .submit(&other, |_| panic!("launched concurrent job"))
            .unwrap_err();
        assert!(error.to_string().contains("another remote job is active"));
        {
            let _lock = project.lock().unwrap();
            reconcile_with(&job, 2, || panic!("live worker has the lock"), |_| panic!()).unwrap();
        }
        worker.join().unwrap().unwrap();
        assert_eq!(job.submitted().unwrap().state, JobState::Cancelled);
        assert!(matches!(
            Events::new(&job).page(cursor).unwrap().0.as_slice(),
            [BuildEvent::Cancelled]
        ));
    });
    project.submit(&other, |_| Ok(())).unwrap();
}
