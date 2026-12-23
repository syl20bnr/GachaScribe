use crate::{
    database::{self, FILE},
    dictionary, migration,
    mini::DesktopPreferences,
    notebook,
    storage::{self, AlignedWord, Clip, Entry, Phase, Settings},
};
use std::{fs, path::Path};
fn capture(root: &Path, config: &Settings) -> Clip {
    let mut clip = Clip::new(root, config);
    clip.transcript = "你好！".into();
    clip.raw_transcript = Some("你好！".into());
    clip.entry = Some(Entry {
        chinese: "你好！".into(),
        pinyin: "Nǐ hǎo!".into(),
        translation: "Bonjour !".into(),
        vocabulary: vec![],
        segments: vec![
            AlignedWord {
                chinese: "你好".into(),
                pinyin: "Nǐ hǎo".into(),
                translation: "bonjour".into(),
            },
            AlignedWord {
                chinese: "！".into(),
                pinyin: String::new(),
                translation: String::new(),
            },
        ],
        uncertainty: vec!["Fragment à confirmer".into()],
    });
    clip
}
#[test]
fn real_sql_constraints_transactions_and_restart() {
    let root = tempfile::tempdir().unwrap();
    database::initialize(root.path(), None).unwrap();
    let mut settings = storage::settings(root.path()).unwrap();
    let original = settings.host_id.clone();
    settings.language = "en".into();
    storage::save_settings(root.path(), &settings).unwrap();
    database::with(root.path(), |s| {
        assert!(
            s.execute("UPDATE preferences SET cue_volume=2", ())
                .is_err()
        );
        assert!(
            s.execute("UPDATE preferences SET active_notebook_id='missing'", ())
                .is_err()
        );
        let result: anyhow::Result<()> = s.transaction(|| {
            s.execute("UPDATE preferences SET target_language='ja'", ())?;
            s.execute("UPDATE preferences SET chinese_script='invalid'", ())?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(s.settings()?.language, "en");
        s.check()
    })
    .unwrap();
    assert_eq!(storage::settings(root.path()).unwrap().host_id, original);
    let clip = capture(root.path(), &settings);
    storage::save_clip(root.path(), &clip).unwrap();
    assert!(notebook::append(root.path(), &clip).unwrap());
    assert!(!notebook::append(root.path(), &clip).unwrap());
    let mut words = dictionary::Dictionary::load(root.path()).unwrap();
    assert!(words.add(root.path(), &clip, 0).unwrap());
    assert!(!words.add(root.path(), &clip, 0).unwrap());
    let restored = storage::load_clip(root.path(), &clip.id).unwrap();
    assert_eq!(restored.raw_transcript, clip.raw_transcript);
    assert!(gachascribe_domain::valid_alignment(
        restored.entry.as_ref().unwrap()
    ));
    assert_eq!(
        dictionary::Dictionary::load(root.path()).unwrap().words[0].sources[0].clip_id,
        clip.id
    );
    assert!(!root.path().join("settings.json").exists());
    assert!(!storage::clip_path(root.path(), &clip.id).exists());
}
#[test]
fn version_one_ready_captures_missing_html_membership_recover_without_duplicates() {
    let root = tempfile::tempdir().unwrap();
    database::initialize(root.path(), None).unwrap();
    let settings = storage::settings(root.path()).unwrap();
    let mut clip = capture(root.path(), &settings);
    clip.phase = Phase::Ready;
    storage::save_clip(root.path(), &clip).unwrap();
    let html = fs::read(&settings.notebook).unwrap();
    database::with(root.path(), |s| {
        assert!(
            !s.library()?
                .phrases
                .iter()
                .any(|p| p.capture_id.as_deref() == Some(&clip.id))
        );
        s.execute("DELETE FROM schema_migrations WHERE version=2", ())?;
        s.execute("PRAGMA user_version=1", ())?;
        Ok(())
    })
    .unwrap();
    database::initialize(root.path(), None).unwrap();
    database::initialize(root.path(), None).unwrap();
    let library = database::with(root.path(), |s| {
        s.check()?;
        s.library()
    })
    .unwrap();
    assert_eq!(
        library
            .phrases
            .iter()
            .filter(|p| p.capture_id.as_deref() == Some(&clip.id))
            .count(),
        1
    );
    assert_eq!(fs::read(&settings.notebook).unwrap(), html);
    assert!(root.path().join("gachascribe.v1-backup.db").is_file());
    assert_eq!(
        storage::load_clip(root.path(), &clip.id).unwrap().id,
        clip.id
    );
}
#[test]
fn migration_preserves_history_audio_auth_paths_and_identifiers() {
    let parent = tempfile::tempdir().unwrap();
    let old = parent.path().join("Eclats");
    fs::create_dir_all(old.join("captures")).unwrap();
    let mut config = Settings::new(&old);
    config.paused = true;
    config.host_id = "urn:uuid:existing-registration".into();
    notebook::seed_reference(&config.notebook).unwrap();
    let mut clip = capture(&old, &config);
    clip.phase = Phase::Enriching;
    let original_html = fs::read_to_string(&config.notebook).unwrap();
    let mut html = original_html.clone();
    let at = html.rfind("</main>").unwrap();
    html.insert_str(at, &notebook::render_card(&clip).unwrap());
    fs::write(&config.notebook, &html).unwrap();
    storage::save(&old.join("settings.json"), &config).unwrap();
    storage::save(&storage::clip_path(&old, &clip.id), &clip).unwrap();
    fs::write(&clip.audio, b"exact-source-media").unwrap();
    let desktop = DesktopPreferences {
        mini: true,
        bar_bottom: false,
        bar_opacity: 0.2,
        ..Default::default()
    };
    storage::save(&old.join("desktop.json"), &desktop).unwrap();
    fs::write(
        old.join("chatgpt-plan.dpapi"),
        b"encrypted-fixture-not-a-real-grant",
    )
    .unwrap();
    let words = serde_json::json!({"version":1,"words":[{"id":"existing-word-id","chinese":"你好","pinyin":"Nǐ hǎo","translation":"bonjour","language":"fr","sources":[{"clip_id":clip.id,"sentence":"你好！","translation":"Bonjour !","audio":clip.audio,"uncertainty":["Note originale"]},{"clip_id":"orphan-source","sentence":"原文","translation":"ancien contexte","audio":old.join("captures/missing.wav"),"uncertainty":["Source incomplète"]}]}]});
    storage::save(&old.join("dictionary.json"), &words).unwrap();
    let source_settings = fs::read(old.join("settings.json")).unwrap();
    let root = migration::Root::prepare_at(parent.path()).unwrap();
    let new = root.path.clone();
    assert_eq!(new, parent.path().join("GachaScribe"));
    assert_eq!(
        fs::read(old.join("settings.json")).unwrap(),
        source_settings
    );
    assert_eq!(
        fs::read(new.join("settings.json")).unwrap(),
        source_settings
    );
    assert_eq!(
        fs::read(new.join("chatgpt-plan.dpapi")).unwrap(),
        fs::read(old.join("chatgpt-plan.dpapi")).unwrap()
    );
    assert_eq!(
        fs::read(new.join("captures").join(clip.audio.file_name().unwrap())).unwrap(),
        b"exact-source-media"
    );
    let restored = storage::settings(&new).unwrap();
    assert_eq!(restored.host_id, config.host_id);
    assert_eq!(
        restored.notebook,
        new.join("notebooks/Vocabulaire NTE.html")
    );
    assert_eq!(storage::desktop(&new).unwrap(), desktop);
    database::with(&new, |s| {
        let library = s.library()?;
        assert_eq!(library.phrases.len(), 21);
        assert_eq!(library.dictionary[0].id, "existing-word-id");
        assert!(library.notice.contains("sans capture"));
        assert!(
            library
                .phrases
                .iter()
                .any(|p| !p.entry.uncertainty.is_empty())
        );
        s.check()
    })
    .unwrap();
    let recovered = storage::recover(&new).unwrap();
    assert_eq!(recovered[0].id, clip.id);
    assert_eq!(recovered[0].phase, Phase::Failed);
    assert_eq!(recovered[0].raw_transcript, clip.raw_transcript);
    drop(root);
    let reopened = migration::Root::prepare_at(parent.path()).unwrap();
    assert_eq!(
        database::with(&reopened.path, |s| Ok(s.library()?.phrases.len())).unwrap(),
        21
    );
    assert!(old.exists());
    assert_eq!(fs::read_to_string(&config.notebook).unwrap(), html);
    assert!(new.join(FILE).is_file());
}
#[test]
fn interrupted_copy_resumes_and_collisions_and_live_locks_refuse() {
    let parent = tempfile::tempdir().unwrap();
    let old = parent.path().join("Eclats");
    fs::create_dir_all(&old).unwrap();
    let config = Settings::new(&old);
    storage::save(&old.join("settings.json"), &config).unwrap();
    let held = migration::Root::isolated(old.clone()).unwrap();
    assert!(migration::Root::prepare_at(parent.path()).is_err());
    drop(held);
    let stage = parent.path().join(".GachaScribe.migrating");
    fs::create_dir_all(stage.join(FILE)).unwrap();
    assert!(migration::Root::prepare_at(parent.path()).is_err());
    assert!(!stage.join("migration-inventory.json").exists());
    fs::remove_dir(stage.join(FILE)).unwrap();
    storage::save(&stage.join("migration-inventory.json"),&serde_json::json!({"source":old,"files":[["settings.json",database::digest_file(&old.join("settings.json")).unwrap()]]})).unwrap();
    fs::create_dir(stage.join(FILE)).unwrap();
    assert!(migration::Root::prepare_at(parent.path()).is_err());
    assert!(stage.join("migration-inventory.json").exists());
    fs::remove_dir(stage.join(FILE)).unwrap();
    let migrated = migration::Root::prepare_at(parent.path()).unwrap();
    assert!(migrated.path.join(FILE).exists());
    drop(migrated);
    fs::write(old.join("late-edit.txt"), b"changed-after-migration").unwrap();
    assert!(migration::Root::prepare_at(parent.path()).is_err());
    let other = tempfile::tempdir().unwrap();
    fs::create_dir_all(other.path().join("Eclats")).unwrap();
    fs::write(other.path().join("Eclats/keep"), b"old").unwrap();
    fs::create_dir_all(other.path().join("GachaScribe")).unwrap();
    fs::write(other.path().join("GachaScribe/keep"), b"new").unwrap();
    assert!(migration::Root::prepare_at(other.path()).is_err());
    assert_eq!(
        fs::read(other.path().join("GachaScribe/keep")).unwrap(),
        b"new"
    );
}
#[test]
fn export_failure_keeps_committed_phrase_and_external_document() {
    let root = tempfile::tempdir().unwrap();
    database::initialize(root.path(), None).unwrap();
    let config = storage::settings(root.path()).unwrap();
    let clip = capture(root.path(), &config);
    let external = b"<html><body>Modification utilisateur</body></html>";
    fs::write(&config.notebook, external).unwrap();
    assert!(notebook::append(root.path(), &clip).is_err());
    assert_eq!(fs::read(&config.notebook).unwrap(), external);
    assert!(
        database::with(root.path(), |s| Ok(s
            .library()?
            .phrases
            .iter()
            .any(|p| p.capture_id.as_deref() == Some(&clip.id))))
        .unwrap()
    );
    let preserved = root.path().join("external-preserved.html");
    fs::rename(&config.notebook, &preserved).unwrap();
    assert!(!notebook::append(root.path(), &clip).unwrap());
    assert!(
        fs::read_to_string(&config.notebook)
            .unwrap()
            .contains("你好！")
    );
    assert_eq!(fs::read(preserved).unwrap(), external);
}

#[test]
fn external_audio_historical_speech_and_missing_legacy_are_preserved() {
    let root = tempfile::tempdir().unwrap();
    database::initialize(root.path(), None).unwrap();
    let config = storage::settings(root.path()).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mut clip = capture(root.path(), &config);
    clip.audio = outside.path().join("original.wav");
    fs::write(&clip.audio, b"external-original").unwrap();
    notebook::append(root.path(), &clip).unwrap();
    assert_eq!(
        storage::load_clip(root.path(), &clip.id).unwrap().audio,
        clip.audio
    );
    assert_eq!(fs::read(&clip.audio).unwrap(), b"external-original");
    database::with(root.path(), |s| {
        let library = s.library()?;
        let uncertain = library
            .phrases
            .iter()
            .find(|p| p.entry.chinese.contains("[陪你"))
            .unwrap();
        assert!(!uncertain.spoken_text.as_ref().unwrap().contains("陪你"));
        assert!(
            uncertain
                .entry
                .uncertainty
                .iter()
                .any(|n| n.contains("incertain"))
        );
        assert_eq!(
            s.query(
                "SELECT source_reference FROM notebooks WHERE source_reference IS NOT NULL",
                (),
                |r| r.get::<String>(0)
            )?,
            ["libfile_e7eb62139d448191b588577a908531c2@18"]
        );
        s.check()
    })
    .unwrap();
    let corrupt = tempfile::tempdir().unwrap();
    fs::write(corrupt.path().join("dictionary.json"), b"not-json-original").unwrap();
    assert!(database::initialize(corrupt.path(), None).is_err());
    assert_eq!(
        fs::read(corrupt.path().join("dictionary.json")).unwrap(),
        b"not-json-original"
    );
    fs::write(
        corrupt.path().join("dictionary.json"),
        b"{\"version\":1,\"words\":[]}",
    )
    .unwrap();
    database::initialize(corrupt.path(), None).unwrap();
    database::initialize(corrupt.path(), None).unwrap();
    assert_eq!(
        database::with(corrupt.path(), |s| Ok(s.library()?.phrases.len())).unwrap(),
        20
    );
}

#[test]
fn custom_roots_external_notebooks_and_case_variants_remain_explicit() {
    let temp = tempfile::tempdir().unwrap();
    let custom = temp.path().join("personal-storage");
    fs::create_dir(&custom).unwrap();
    let external = temp.path().join("separate-notebook.html");
    fs::write(&external, b"<html><body>External untouched</body></html>").unwrap();
    let mut config = Settings::new(&custom);
    config.notebooks = vec![external.clone()];
    config.notebook = external.clone();
    config.host_id = "preserved-custom-registration".into();
    storage::save(&custom.join("settings.json"), &config).unwrap();
    let guard = migration::Root::isolated(custom.clone()).unwrap();
    database::initialize(&guard.path, None).unwrap();
    let restored = storage::settings(&guard.path).unwrap();
    assert_eq!(restored.notebook, external);
    assert_eq!(restored.host_id, config.host_id);
    assert_eq!(
        fs::read(&external).unwrap(),
        b"<html><body>External untouched</body></html>"
    );
    assert!(!temp.path().join("GachaScribe").exists());
    // Windows alone writes the same folder in several cases.
    #[cfg(windows)]
    assert_eq!(
        storage::relative_to(
            Path::new(r"c:\DATA\ECLATS\captures\a.wav"),
            Path::new(r"C:\Data\Eclats")
        )
        .unwrap(),
        Path::new(r"captures\a.wav")
    );
}

#[test]
fn durable_database_is_never_recreated_as_a_disposable_cache() {
    let root = tempfile::tempdir().unwrap();
    database::initialize(root.path(), None).unwrap();
    let before = database::with(root.path(), |s| s.library()).unwrap();
    let path = root.path().join(FILE);
    let backup = root.path().join("recovery.db");
    fs::copy(&path, &backup).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(database::initialize(root.path(), None).is_err());
    assert!(!path.exists());
    fs::copy(&backup, &path).unwrap();
    database::initialize(root.path(), None).unwrap();
    assert_eq!(
        database::with(root.path(), |s| Ok(s.library()?.phrases.len())).unwrap(),
        before.phrases.len()
    );
}

#[test]
fn html_only_import_keeps_exported_vocabulary_and_edited_copies_independent() {
    let temp = tempfile::tempdir().unwrap();
    database::initialize(temp.path(), None).unwrap();
    let config = storage::settings(temp.path()).unwrap();
    let mut clip = capture(temp.path(), &config);
    clip.entry.as_mut().unwrap().vocabulary.push(storage::Word {
        chinese: "你好".into(),
        pinyin: "nǐ hǎo".into(),
        translation: "bonjour · salut".into(),
    });
    notebook::append(temp.path(), &clip).unwrap();
    let html = fs::read_to_string(&config.notebook).unwrap();
    let other = tempfile::tempdir().unwrap();
    fs::create_dir_all(other.path().join("notebooks")).unwrap();
    let mut settings = Settings::new(other.path());
    settings.notebook = other.path().join("notebooks/import.html");
    settings.notebooks = vec![settings.notebook.clone()];
    fs::write(&settings.notebook, &html).unwrap();
    storage::save(&other.path().join("settings.json"), &settings).unwrap();
    database::initialize(other.path(), None).unwrap();
    let library = database::with(other.path(), |s| s.library()).unwrap();
    let imported = library
        .phrases
        .iter()
        .find(|p| p.entry.chinese == "你好！")
        .unwrap();
    assert_eq!(imported.entry.vocabulary[0].translation, "bonjour · salut");
    assert!(imported.capture_id.is_none());
    let edited = temp.path().join("notebooks/edited.html");
    fs::write(&edited, html.replace("Bonjour !", "Correction personnelle")).unwrap();
    let mut settings = config.clone();
    settings.notebooks.push(edited);
    storage::save_settings(temp.path(), &settings).unwrap();
    let library = database::with(temp.path(), |s| s.library()).unwrap();
    assert!(
        library
            .phrases
            .iter()
            .any(|p| p.entry.translation == "Correction personnelle" && p.capture_id.is_none())
    );
    assert_eq!(
        storage::load_clip(temp.path(), &clip.id)
            .unwrap()
            .entry
            .unwrap()
            .translation,
        "Bonjour !"
    );
}

#[test]
fn legacy_worker_sidecar_and_internal_model_paths_survive_renaming() {
    let parent = tempfile::tempdir().unwrap();
    let old = parent.path().join("Eclats");
    fs::create_dir_all(old.join("captures")).unwrap();
    let mut config = Settings::new(&old);
    config.model_dir = old.join("models/whisper");
    fs::create_dir_all(&config.model_dir).unwrap();
    fs::write(config.model_dir.join("fixture.txt"), b"package-fixture").unwrap();
    let mut clip = capture(&old, &config);
    clip.entry = None;
    clip.raw_transcript = None;
    clip.transcript = "头发".into();
    storage::save(&storage::clip_path(&old, &clip.id), &clip).unwrap();
    storage::save(&clip.audio.with_extension("transcript.json"), &"頭髮").unwrap();
    storage::save(&old.join("settings.json"), &config).unwrap();
    let root = migration::Root::prepare_at(parent.path()).unwrap();
    assert_eq!(
        storage::load_clip(&root.path, &clip.id)
            .unwrap()
            .raw_transcript
            .as_deref(),
        Some("頭髮")
    );
    assert_eq!(
        storage::settings(&root.path).unwrap().model_dir,
        root.path.join("models/whisper")
    );
    assert!(root.path.join("models/whisper/fixture.txt").exists());
}
