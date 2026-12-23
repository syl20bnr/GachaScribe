//! Durable relational application storage. Never uses CubeCL's disposable cache.
use crate::{
    dictionary,
    mini::DesktopPreferences,
    script::ChineseScript,
    storage::{self, Clip, Entry, Settings},
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

const SCHEMA: &str = include_str!("schema.sql");
// Versioned Rust data migration; no schema-1 checksum is changed.
const COMPLETED_MEMBERSHIPS: &str =
    "v2: restore notebook membership of completed legacy captures; preserve HTML and deduplication";
pub const FILE: &str = "gachascribe.db";
const CREATED: &str = "database-created.json";
// All short database operations are serialized, including opening/closing the
// native engine. Capture PCM and inference never hold this guard. There is no
// second live database object for the same file, or unbounded connection pool.
static WRITER: Mutex<()> = Mutex::new(());

pub struct Store {
    root: PathBuf,
    connection: turso::Connection,
    _database: turso::Database,
}
pub fn with<T>(root: &Path, action: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
    let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let store = Store::open(root)?;
    action(&store)
}
fn text(path: &Path) -> Result<&str> {
    path.to_str().context("Chemin non UTF-8 : fichier conservé")
}
pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn digest_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
impl Store {
    pub fn selected_word(
        &self,
        save: &gachascribe_domain::SaveWord,
    ) -> Result<(storage::Word, String, dictionary::Source)> {
        let entry = self.entry(&save.phrase_id)?.context("Phrase absente")?;
        let word = if save.vocabulary {
            entry
                .vocabulary
                .get(save.position)
                .context("Mot absent")?
                .clone()
        } else {
            ensure!(
                gachascribe_domain::valid_alignment(&entry),
                "Groupes de mots indisponibles"
            );
            let group = entry.segments.get(save.position).context("Groupe absent")?;
            storage::Word {
                chinese: group.chinese.clone(),
                pinyin: group.pinyin.clone(),
                translation: gachascribe_domain::meaning(&entry, save.position)
                    .context("Sens indisponible")?
                    .into(),
            }
        };
        let (language, id, audio) = self.query("SELECT translations.target_language,COALESCE(captures.id,phrases.id),captures.audio_path FROM translations JOIN phrases ON phrase_id=phrases.id LEFT JOIN captures ON captures.id=capture_id WHERE translations.id=?1",[save.phrase_id.as_str()],|r|Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<Option<String>>(2)?)))?.pop().context("Source absente")?;
        Ok((
            word,
            language,
            dictionary::Source {
                clip_id: id,
                sentence: entry.chinese,
                translation: entry.translation,
                audio: audio.map(|p| self.resolve(p)).unwrap_or_default(),
                uncertainty: entry.uncertainty,
            },
        ))
    }
    pub fn library(&self) -> Result<gachascribe_domain::Library> {
        let notebooks = self.query("SELECT id,name FROM notebooks ORDER BY rowid", (), |r| {
            Ok(gachascribe_domain::Notebook {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?;
        let rows=self.query("SELECT translations.id,notebook_id,capture_id,target_language,chinese_script FROM notebook_entries JOIN translations ON translation_id=translations.id JOIN phrases ON phrase_id=phrases.id ORDER BY notebook_id,position",(),|r|Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<Option<String>>(2)?,r.get::<String>(3)?,r.get::<Option<String>>(4)?)))?;
        let phrases = rows
            .into_iter()
            .map(|(id, notebook_id, capture_id, language, script)| {
                Ok(gachascribe_domain::Phrase {
                    entry: self.entry(&id)?.context("Phrase absente")?,
                    spoken_text: self.query("SELECT spoken_text FROM phrases JOIN translations ON phrase_id=phrases.id WHERE translations.id=?1",[id.as_str()],|r|r.get::<Option<String>>(0))?.pop().flatten(),
                    id,
                    notebook_id,
                    capture_id,
                    language,
                    script,
                })
            })
            .collect::<Result<_>>()?;
        let dictionary = self
            .dictionary()?
            .words
            .into_iter()
            .map(|w| gachascribe_domain::DictionaryWord {
                id: w.id,
                chinese: w.chinese,
                pinyin: w.pinyin,
                translation: w.translation,
                language: w.language,
                sources: w.sources.len(),
                contexts: w
                    .sources
                    .into_iter()
                    .map(|source| gachascribe_domain::DictionaryContext {
                        sentence: source.sentence,
                        translation: source.translation,
                        uncertainty: source.uncertainty,
                    })
                    .collect(),
            })
            .collect();
        let notice = self
            .query(
                "SELECT detail FROM legacy_imports WHERE status='warning'",
                (),
                |r| r.get::<String>(0),
            )?
            .join(" · ");
        Ok(gachascribe_domain::Library {
            notebooks,
            phrases,
            dictionary,
            notice,
            active_notebook: self
                .query(
                    "SELECT active_notebook_id FROM preferences WHERE id=1",
                    (),
                    |r| r.get::<String>(0),
                )?
                .pop()
                .unwrap_or_default(),
            target_language: self.settings()?.language,
        })
    }
    pub fn dictionary(&self) -> Result<dictionary::Dictionary> {
        let mut words = self.query(
            "SELECT id,hanzi,pinyin,meaning,target_language FROM dictionary_entries ORDER BY rowid",
            (),
            |r| {
                Ok(dictionary::Word {
                    id: r.get(0)?,
                    chinese: r.get(1)?,
                    pinyin: r.get(2)?,
                    translation: r.get(3)?,
                    language: r.get(4)?,
                    sources: vec![],
                })
            },
        )?;
        for word in &mut words {
            let rows = self.query("SELECT clip_id,sentence,translation,audio_path,uncertainty_json FROM dictionary_sources WHERE dictionary_entry_id=?1 ORDER BY rowid", [word.id.as_str()], |r| Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<String>(2)?,r.get::<String>(3)?,r.get::<String>(4)?)))?;
            word.sources = rows
                .into_iter()
                .map(|(clip_id, sentence, translation, audio, notes)| {
                    Ok(dictionary::Source {
                        clip_id,
                        sentence,
                        translation,
                        audio: self.resolve(audio),
                        uncertainty: serde_json::from_str(&notes)?,
                    })
                })
                .collect::<Result<_>>()?;
        }
        let mut value = dictionary::Dictionary::default();
        value.words = words;
        value.revision = self
            .query(
                "SELECT dictionary_revision FROM preferences WHERE id=1",
                (),
                |r| r.get::<i64>(0),
            )?
            .pop()
            .unwrap_or(0);
        value.rebuild_index();
        Ok(value)
    }
    pub fn save_dictionary(
        &self,
        value: &dictionary::Dictionary,
        expected: Option<i64>,
    ) -> Result<i64> {
        ensure!(
            value.version == 1,
            "Version de dictionnaire inconnue : source conservée"
        );
        let revision = self.query(
            "SELECT dictionary_revision FROM preferences WHERE id=1",
            (),
            |r| r.get::<i64>(0),
        )?[0];
        ensure!(
            expected.is_none_or(|v| v == revision),
            "Dictionnaire modifié ailleurs : rechargez-le"
        );
        for word in &value.words {
            self.execute("INSERT INTO dictionary_entries VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO NOTHING", turso::params![word.id.as_str(),word.chinese.as_str(),word.pinyin.as_str(),word.translation.as_str(),word.language.to_lowercase(),dictionary::key(&word.chinese),dictionary::key(&word.pinyin),dictionary::key(&word.translation)])?;
            for source in &word.sources {
                let candidate = format!("{}:{}", source.clip_id, word.language);
                let related = self
                    .query(
                        "SELECT id FROM translations WHERE id=?1",
                        [candidate.as_str()],
                        |r| r.get::<String>(0),
                    )?
                    .pop();
                self.execute("INSERT INTO dictionary_sources VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(dictionary_entry_id,source_key) DO NOTHING", turso::params![word.id.as_str(),source.clip_id.as_str(),related,source.clip_id.as_str(),source.sentence.as_str(),source.translation.as_str(),self.path_key(&source.audio)?,serde_json::to_string(&source.uncertainty)?])?;
            }
        }
        self.execute(
            "UPDATE preferences SET dictionary_revision=dictionary_revision+1 WHERE id=1",
            (),
        )?;
        Ok(revision + 1)
    }
    fn import_html(&self, notebook: &str, html: &str) -> Result<()> {
        use scraper::{Html, Selector};
        let document = Html::parse_document(html);
        let selector = |s: &str| Selector::parse(s).expect("constant HTML selector");
        let articles = selector("article.phrase, article.lc-card");
        for (index, article) in document.select(&articles).enumerate() {
            let content = |s: &str| {
                article
                    .select(&selector(s))
                    .next()
                    .map(|v| v.text().collect::<String>().trim().to_owned())
                    .unwrap_or_default()
            };
            let chinese = content(".zh, h2");
            if chinese.is_empty() {
                self.report(
                    &format!("notebook:{notebook}:{index}"),
                    html.as_bytes(),
                    "warning",
                    "Entrée HTML incomplète conservée dans le document original",
                )?;
                continue;
            }
            let entry = Entry {
                chinese,
                pinyin: content(".pinyin, .lc-pinyin"),
                translation: content(".fr, p[lang]"),
                segments: vec![],
                vocabulary: article
                    .select(&selector(".tok, .lc-word"))
                    .map(|token| {
                        let field = |s: &str| {
                            token
                                .select(&selector(s))
                                .next()
                                .map(|n| n.text().collect::<String>().trim().to_owned())
                                .unwrap_or_default()
                        };
                        if token.value().classes().any(|c| c == "lc-word") {
                            let tooltip = field("[role=tooltip]");
                            let all = token.text().collect::<String>();
                            let (pinyin, translation) =
                                tooltip.split_once(" · ").unwrap_or(("", ""));
                            storage::Word {
                                chinese: all.strip_suffix(&tooltip).unwrap_or("").trim().into(),
                                pinyin: pinyin.into(),
                                translation: translation.into(),
                            }
                        } else {
                            storage::Word {
                                chinese: field(".tok-zh"),
                                pinyin: field(".tok-py"),
                                translation: field(".tok-fr"),
                            }
                        }
                    })
                    .collect(),
                uncertainty: article
                    .select(&selector(".note, details"))
                    .map(|n| n.text().collect::<String>().trim().to_owned())
                    .collect(),
            };
            let language = article
                .select(&selector("p[lang]"))
                .next()
                .and_then(|n| n.value().attr("lang"))
                .unwrap_or(if article.select(&selector(".fr")).next().is_some() {
                    "fr"
                } else {
                    "und"
                });
            let capture_id = article.value().attr("data-capture-id");
            let existing = if let Some(capture) = capture_id {
                self.query(
                    "SELECT id FROM translations WHERE id=?1",
                    [format!("{capture}:{language}")],
                    |r| r.get::<String>(0),
                )?
                .pop()
            } else {
                None
            };
            let existing = if let Some(id) = existing {
                self.entry(&id)?
                    .filter(|saved| {
                        saved.chinese == entry.chinese
                            && saved.pinyin == entry.pinyin
                            && saved.translation == entry.translation
                    })
                    .map(|_| id)
            } else {
                None
            };
            let linked = existing.is_some();
            let id = if let Some(existing) = existing {
                existing
            } else {
                self.save_entry(
                    &format!("html:{notebook}:{index}"),
                    None,
                    None,
                    language,
                    &entry,
                    "html",
                )?
            };
            // Only the original author's explicit speech control is read. The
            // visible historic text can contain uncertainty that was excluded
            // from pronunciation; no segmentation or missing speech is guessed.
            let spoken = article
                .select(&selector("button[data-text]"))
                .next()
                .and_then(|n| n.value().attr("data-text"))
                .map(str::to_owned)
                .or_else(|| {
                    article
                        .select(&selector("button[onclick]"))
                        .next()
                        .and_then(|n| n.value().attr("onclick"))
                        .and_then(|call| call.strip_prefix("speak('"))
                        .and_then(|s| s.split_once("',").map(|v| v.0.to_owned()))
                });
            if !linked || spoken.is_some() {
                self.execute("UPDATE phrases SET spoken_text=?1 WHERE id=(SELECT phrase_id FROM translations WHERE id=?2)",turso::params![spoken,id.as_str()])?;
            }
            self.execute(
                "INSERT INTO notebook_entries VALUES(?1,?2,?3,?4,1) ON CONFLICT DO NOTHING",
                turso::params![
                    notebook,
                    id,
                    index as i64,
                    format!("{}:{language}", crate::notebook::normalize(&entry.chinese))
                ],
            )?;
        }
        Ok(())
    }
    pub fn append(&self, clip: &Clip) -> Result<bool> {
        self.save_clip(clip)?;
        let entry = clip.entry.as_ref().context("Enrichissement absent")?;
        ensure!(
            !crate::notebook::normalize(&entry.chinese).is_empty(),
            "Aucun texte chinois fiable"
        );
        let notebook = self.notebook(&clip.notebook)?;
        let translation = format!("{}:{}", clip.id, clip.language);
        Ok(self.execute("INSERT INTO notebook_entries SELECT ?1,?2,COALESCE(MAX(position)+1,0),?3,0 FROM notebook_entries WHERE notebook_id=?1 ON CONFLICT DO NOTHING", turso::params![notebook,translation,format!("{}:{}",crate::notebook::normalize(&entry.chinese),clip.language)])? > 0)
    }
    pub fn export(&self, path: &Path) -> Result<()> {
        let key = self.path_key(path)?;
        let (id, mut html, expected) = self
            .query(
                "SELECT id,base_html,export_hash FROM notebooks WHERE export_path=?1",
                [key.as_str()],
                |r| {
                    Ok((
                        r.get::<String>(0)?,
                        r.get::<String>(1)?,
                        r.get::<Option<String>>(2)?,
                    ))
                },
            )?
            .pop()
            .context("Carnet absent")?;
        let current = if path.exists() {
            Some(digest(&std::fs::read(path)?))
        } else {
            None
        };
        ensure!(
            current.is_none() || current == expected,
            "HTML modifié à l’extérieur : conservé. Importez une copie avant de réexporter. La base contient la nouvelle phrase."
        );
        let ids = self.query("SELECT translations.phrase_id,target_language FROM notebook_entries JOIN translations ON translation_id=translations.id WHERE notebook_id=?1 AND embedded=0 ORDER BY position",[id.as_str()],|r|Ok((r.get::<String>(0)?,r.get::<String>(1)?)))?;
        let clips = self.clips()?;
        let mut cards = String::new();
        for (phrase, language) in ids {
            let clip = clips
                .iter()
                .find(|c| c.id == phrase && c.language == language)
                .context("Référence de capture absente : export conservé")?;
            cards.push_str(&crate::notebook::render_card(clip)?);
        }
        if !cards.is_empty() {
            let lower = html.to_lowercase();
            let at = lower
                .rfind("</main>")
                .or_else(|| lower.rfind("</body>"))
                .context("HTML incomplet : base conservée, export impossible")?;
            if !html.contains("id=\"lc-extension\"") {
                cards.insert_str(0, include_str!("../assets/notebook-extension.html"));
            }
            html.insert_str(at, &cards);
        }
        if current.as_ref() != Some(&digest(html.as_bytes())) {
            if path.exists() {
                let backup = path.with_extension(format!("{}.bak.html", uuid::Uuid::new_v4()));
                std::fs::copy(path, backup)?;
            }
            storage::atomic_write(path, html.as_bytes())?;
        }
        self.execute(
            "UPDATE notebooks SET export_hash=?1 WHERE id=?2",
            turso::params![digest(html.as_bytes()), id],
        )?;
        Ok(())
    }
    fn report(&self, path: &str, bytes: &[u8], status: &str, detail: &str) -> Result<()> {
        self.execute("INSERT INTO legacy_imports VALUES(?1,?2,?3,?4) ON CONFLICT(source_path) DO UPDATE SET sha256=excluded.sha256,status=excluded.status,detail=excluded.detail",turso::params![path,digest(bytes),status,detail])?;
        Ok(())
    }
    fn restore_completed_memberships(&self) -> Result<()> {
        for clip in self.clips()? {
            if clip.phase != storage::Phase::Ready {
                continue;
            }
            if clip
                .entry
                .as_ref()
                .is_none_or(|e| crate::notebook::normalize(&e.chinese).is_empty())
            {
                self.report(&format!("membership:{}", clip.id), b"", "warning", "Capture terminée sans phrase complète : source conservée, rattachement au carnet à vérifier")?;
                continue;
            }
            self.append(&clip)?;
        }
        Ok(())
    }
}

/// One transaction imports a legacy snapshot. Errors never mark it complete,
/// and the original files remain untouched and available for another attempt.
pub fn initialize(root: &Path, seed: Option<&Settings>) -> Result<()> {
    std::fs::create_dir_all(root.join("captures"))?;
    with(root, |s| {
        if !s
            .query(
                "SELECT status FROM legacy_imports WHERE source_path='bootstrap'",
                (),
                |r| r.get::<String>(0),
            )?
            .is_empty()
        {
            return Ok(());
        }
        let source: Option<PathBuf> = if root.join("migration-source.json").exists() {
            Some(storage::load(&root.join("migration-source.json"))?)
        } else {
            None
        };
        let rebase = |p: &Path| {
            source
                .as_ref()
                .and_then(|old| storage::relative_to(p, old))
                .map(|tail| root.join(tail))
                .unwrap_or_else(|| p.into())
        };
        let settings_file = root.join("settings.json");
        let mut config: Settings = if settings_file.exists() {
            storage::load(&settings_file)?
        } else {
            seed.cloned().unwrap_or_else(|| Settings::new(root))
        };
        config.notebook = rebase(&config.notebook);
        config.notebooks = config.notebooks.iter().map(|p| rebase(p)).collect();
        config.model_dir = rebase(&config.model_dir);
        if config.notebook == root.join("notebooks/Vocabulaire NTE.html") {
            crate::notebook::seed_reference(&config.notebook)?;
        } else {
            crate::notebook::ensure(&config.notebook)?;
        }
        let mut clips = vec![];
        let mut raw_warnings = vec![];
        if root.join("captures").exists() {
            for file in std::fs::read_dir(root.join("captures"))? {
                let path = file?.path();
                if path.extension().is_some_and(|v| v == "json")
                    && path
                        .file_stem()
                        .and_then(|v| v.to_str())
                        .is_some_and(|v| v.parse::<uuid::Uuid>().is_ok())
                {
                    let mut clip: Clip = storage::load(&path)?;
                    clip.audio = rebase(&clip.audio);
                    clip.notebook = rebase(&clip.notebook);
                    let sidecar = clip.audio.with_extension("transcript.json");
                    if clip.raw_transcript.is_none() && sidecar.is_file() {
                        match storage::load::<String>(&sidecar) {
                            Ok(raw) => clip.raw_transcript = Some(raw),
                            Err(_) => raw_warnings.push(sidecar),
                        }
                    }
                    clips.push((path, clip));
                }
            }
        }
        // Snapshot the legacy metadata before any SQL import. No JSON is written
        // again after bootstrap; it remains recovery material, not a second store.
        for name in ["settings.json", "desktop.json", "dictionary.json"] {
            let path = root.join(name);
            if path.is_file() {
                let backup = root.join("legacy-backup").join(name);
                if !backup.exists() {
                    std::fs::create_dir_all(backup.parent().unwrap())?;
                    std::fs::copy(path, backup)?;
                }
            }
        }
        s.transaction(|| {
            for path in &raw_warnings {s.report(text(path)?,&std::fs::read(path)?,"warning","Transcription brute incomplète : fichier source conservé")?;}
            // Captures first: notebook registration may also import historical
            // HTML. Those rows are immutable and retain their original markup.
            s.save_settings(&config)?;
            for (path,clip) in &clips {s.save_clip(clip)?;s.report(text(path)?,&std::fs::read(path)?,"imported","")?; if !clip.audio.exists(){s.report(&format!("audio:{}",clip.id),b"","warning","Audio absent : transcription et référence conservées")?;} }
            // Rebind cards that also have legacy capture metadata, without
            // duplicating an imported phrase beside its enriched capture.
            s.batch("DELETE FROM notebook_entries; DELETE FROM word_groups WHERE translation_id IN(SELECT translations.id FROM translations JOIN phrases ON phrase_id=phrases.id WHERE origin='html'); DELETE FROM vocabulary_items WHERE translation_id IN(SELECT translations.id FROM translations JOIN phrases ON phrase_id=phrases.id WHERE origin='html'); DELETE FROM translations WHERE phrase_id IN(SELECT id FROM phrases WHERE origin='html'); DELETE FROM phrases WHERE origin='html';")?;
            for (id,html) in s.query("SELECT id,base_html FROM notebooks",(),|r|Ok((r.get::<String>(0)?,r.get::<String>(1)?)))? {s.import_html(&id,&html)?;}
            s.restore_completed_memberships()?;
            if root.join("desktop.json").is_file(){s.save_desktop(&storage::load(&root.join("desktop.json"))?)?;}
            if root.join("dictionary.json").is_file(){
                let mut value:dictionary::Dictionary=storage::load(&root.join("dictionary.json"))?;
                for word in &mut value.words {for source in &mut word.sources{source.audio=rebase(&source.audio);}}
                s.save_dictionary(&value,None)?;
                let orphans=s.query("SELECT COUNT(*) FROM dictionary_sources WHERE translation_id IS NULL",(),|r|r.get::<i64>(0))?[0];
                if orphans>0{s.report("dictionary-orphans",b"","warning",&format!("{orphans} contextes sans capture liée : instantanés conservés"))?;}
            }
            s.check()?; s.report("bootstrap",b"1","complete","")
        })
    })?;
    if !root.join(CREATED).is_file() {
        storage::save(
            &root.join(CREATED),
            &serde_json::json!({"version":1,"database":FILE}),
        )?;
    }
    Ok(())
}
pub fn warnings(root: &Path) -> Result<String> {
    with(root, |s| {
        Ok(s.query(
            "SELECT detail FROM legacy_imports WHERE status='warning'",
            (),
            |r| r.get::<String>(0),
        )?
        .join(" · "))
    })
}
impl Store {
    fn open(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root)?;
        let path = root.join(FILE);
        let initialized = root.join(CREATED).is_file();
        ensure!(
            !initialized || path.is_file(),
            "Base SQL absente : restauration explicite requise. Les anciens JSON ne remplacent pas la source de vérité."
        );
        // The application owns an exclusive instance lock; no experimental
        // multiprocess WAL, MVCC, cloud, sync, encryption or cache schema.
        let database = pollster::block_on(turso::Builder::new_local(text(&path)?).build())?;
        let connection = database.connect()?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        pollster::block_on(connection.pragma_update("foreign_keys", "ON"))?;
        let store = Self {
            root: root.into(),
            connection,
            _database: database,
        };
        let version = store.query("PRAGMA user_version", (), |r| r.get::<i64>(0))?[0];
        ensure!(
            !initialized || version > 0,
            "Base SQL vide : restauration explicite requise, copies conservées"
        );
        ensure!(
            version <= 2,
            "Base créée par une version plus récente : conservée sans modification"
        );
        if version == 0 {
            store.transaction(|| {
                store.batch(SCHEMA)?;
                store.execute(
                    "INSERT INTO schema_migrations VALUES(1,?1,strftime('%s','now'))",
                    [digest(SCHEMA.as_bytes())],
                )?;
                store.batch("PRAGMA user_version=1")
            })?;
        }
        let checksum = store.query(
            "SELECT checksum FROM schema_migrations WHERE version=1",
            (),
            |r| r.get::<String>(0),
        )?;
        ensure!(
            checksum == [digest(SCHEMA.as_bytes())],
            "Schéma SQL inconnu : base conservée"
        );
        if version < 2 {
            // Checkpoint before copying: a standalone file backup must include
            // all committed data, rather than omit a live WAL.
            if version == 1 {
                let checkpoint =
                    store.query("PRAGMA wal_checkpoint(TRUNCATE)", (), |r| r.get::<i64>(0))?;
                ensure!(
                    checkpoint == [0],
                    "Sauvegarde SQL occupée : migration reportée"
                );
                let backup = root.join("gachascribe.v1-backup.db");
                if !backup.exists() {
                    storage::atomic_copy(&path, &backup)?;
                }
            }
            store.transaction(|| {
                store.restore_completed_memberships()?;
                store.execute(
                    "INSERT INTO schema_migrations VALUES(2,?1,strftime('%s','now'))",
                    [digest(COMPLETED_MEMBERSHIPS.as_bytes())],
                )?;
                store.batch("PRAGMA user_version=2")?;
                store.check()
            })?;
        }
        ensure!(
            store.query(
                "SELECT checksum FROM schema_migrations WHERE version=2",
                (),
                |r| r.get::<String>(0)
            )? == [digest(COMPLETED_MEMBERSHIPS.as_bytes())],
            "Migration de données inconnue : base conservée"
        );
        Ok(store)
    }
    pub fn execute(&self, sql: &str, params: impl turso::IntoParams) -> Result<u64> {
        Ok(pollster::block_on(self.connection.execute(sql, params))?)
    }
    fn batch(&self, sql: &str) -> Result<()> {
        pollster::block_on(self.connection.execute_batch(sql))?;
        Ok(())
    }
    pub fn query<T>(
        &self,
        sql: &str,
        params: impl turso::IntoParams,
        mut map: impl FnMut(&turso::Row) -> turso::Result<T>,
    ) -> Result<Vec<T>> {
        pollster::block_on(async {
            let mut rows = self.connection.query(sql, params).await?;
            let mut result = vec![];
            while let Some(row) = rows.next().await? {
                result.push(map(&row)?);
            }
            Ok::<_, turso::Error>(result)
        })
        .map_err(Into::into)
    }
    pub fn transaction<T>(&self, body: impl FnOnce() -> Result<T>) -> Result<T> {
        let tx = pollster::block_on(self.connection.unchecked_transaction())?;
        match body() {
            Ok(value) => {
                pollster::block_on(tx.commit())?;
                Ok(value)
            }
            Err(error) => {
                let _ = pollster::block_on(tx.rollback());
                Err(error)
            }
        }
    }
    fn path_key(&self, path: &Path) -> Result<String> {
        Ok(
            text(&storage::relative_to(path, &self.root).unwrap_or_else(|| path.into()))?
                .to_owned(),
        )
    }
    fn resolve(&self, value: String) -> PathBuf {
        let p = PathBuf::from(value);
        if p.is_absolute() || p.as_os_str().is_empty() {
            p
        } else {
            self.root.join(p)
        }
    }
    pub fn notebook(&self, path: &Path) -> Result<String> {
        let path_key = self.path_key(path)?;
        if let Some(id) = self
            .query(
                "SELECT id FROM notebooks WHERE export_path=?1",
                [path_key.as_str()],
                |r| r.get::<String>(0),
            )?
            .pop()
        {
            return Ok(id);
        }
        let html = if path.is_file() {
            std::fs::read_to_string(path)
                .with_context(|| format!("Carnet illisible : {}", path.display()))?
        } else {
            include_str!("../assets/notebook-template.html").into()
        };
        let id = uuid::Uuid::new_v4().to_string();
        let hash = path.is_file().then(|| digest(html.as_bytes()));
        let reference = (html.as_bytes()
            == include_bytes!("../assets/vocabulaire_chinois_NTE.html"))
        .then_some("libfile_e7eb62139d448191b588577a908531c2@18");
        self.execute("INSERT INTO notebooks(id,name,export_path,base_html,export_hash,source_reference) VALUES(?1,?2,?3,?4,?5,?6)", turso::params![id.as_str(),path.file_stem().unwrap_or_default().to_string_lossy().as_ref(),path_key,html.as_str(),hash,reference])?;
        self.import_html(&id, &html)?;
        Ok(id)
    }
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        for path in &settings.notebooks {
            self.notebook(path)?;
        }
        let active = self.notebook(&settings.notebook)?;
        self.execute("INSERT INTO preferences(id,active_notebook_id,target_language,chinese_script,hotkey,cue_volume,paused,model_dir,preset,inference_model,host_id,mini,bar_bottom,bar_opacity,topmost,full_width,full_height) VALUES(1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0,1,0.82,1,980,720) ON CONFLICT(id) DO UPDATE SET active_notebook_id=excluded.active_notebook_id,target_language=excluded.target_language,chinese_script=excluded.chinese_script,hotkey=excluded.hotkey,cue_volume=excluded.cue_volume,paused=excluded.paused,model_dir=excluded.model_dir,preset=excluded.preset,inference_model=excluded.inference_model,host_id=excluded.host_id",
            turso::params![active,settings.language.as_str(),settings.chinese_script.key(),settings.hotkey.as_str(),settings.cue_volume as f64,settings.paused,self.path_key(&settings.model_dir)?,settings.preset.as_str(),settings.inference_model.as_str(),settings.host_id.as_str()])?;
        Ok(())
    }
    pub fn settings(&self) -> Result<Settings> {
        let mut settings = self.query("SELECT hotkey,export_path,target_language,chinese_script,model_dir,preset,inference_model,paused,host_id,cue_volume FROM preferences JOIN notebooks ON notebooks.id=active_notebook_id WHERE preferences.id=1", (), |r| Ok(Settings {
            hotkey:r.get(0)?,notebook:PathBuf::from(r.get::<String>(1)?),notebooks:vec![], language:r.get(2)?,chinese_script:if r.get::<String>(3)?=="traditional" {ChineseScript::Traditional}else{ChineseScript::Simplified},model_dir:PathBuf::from(r.get::<String>(4)?),preset:r.get(5)?,inference_model:r.get(6)?,paused:r.get::<i64>(7)?!=0,host_id:r.get(8)?,cue_volume:r.get::<f64>(9)? as f32
        }))?.pop().context("Préférences absentes")?;
        settings.notebook = self.resolve(settings.notebook.to_string_lossy().into_owned());
        settings.model_dir = self.resolve(settings.model_dir.to_string_lossy().into_owned());
        settings.notebooks = self
            .query(
                "SELECT export_path FROM notebooks ORDER BY rowid",
                (),
                |r| r.get::<String>(0),
            )?
            .into_iter()
            .map(|p| self.resolve(p))
            .collect();
        Ok(settings)
    }
    pub fn desktop(&self) -> Result<DesktopPreferences> {
        // The columns of window positions belong to versions before 0.2.
        let kept = self.query(
            "SELECT mini,bar_bottom,bar_opacity,topmost FROM preferences WHERE id=1",
            (),
            |r| {
                Ok(DesktopPreferences {
                    mini: r.get::<i64>(0)? != 0,
                    bar_bottom: r.get::<i64>(1)? != 0,
                    bar_opacity: r.get::<f64>(2)? as f32,
                    topmost: r.get::<i64>(3)? != 0,
                })
            },
        )?;
        Ok(kept.into_iter().next_back().unwrap_or_default())
    }
    pub fn save_desktop(&self, p: &DesktopPreferences) -> Result<()> {
        self.execute(
            "UPDATE preferences SET mini=?1,bar_bottom=?2,bar_opacity=?3,topmost=?4 WHERE id=1",
            turso::params![p.mini, p.bar_bottom, p.bar_opacity as f64, p.topmost],
        )?;
        Ok(())
    }
    pub fn save_clip(&self, clip: &Clip) -> Result<()> {
        let notebook = self.notebook(&clip.notebook)?;
        self.execute("INSERT INTO captures VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(id) DO UPDATE SET raw_transcript=excluded.raw_transcript,transcript=excluded.transcript,phase=excluded.phase,error=excluded.error", turso::params![clip.id.as_str(),clip.created as i64,self.path_key(&clip.audio)?,notebook,clip.language.as_str(),clip.chinese_script.key(),clip.raw_transcript.clone(),clip.transcript.as_str(),format!("{:?}",clip.phase),clip.error.clone()])?;
        if let Some(entry) = &clip.entry {
            self.save_entry(
                &clip.id,
                Some(&clip.id),
                Some(clip.chinese_script.key()),
                &clip.language,
                entry,
                "capture",
            )?;
        }
        Ok(())
    }
    fn save_entry(
        &self,
        id: &str,
        capture: Option<&str>,
        script: Option<&str>,
        language: &str,
        entry: &Entry,
        origin: &str,
    ) -> Result<String> {
        self.execute("INSERT INTO phrases(id,capture_id,hanzi,pinyin,chinese_script,phrase_key,origin,spoken_text) VALUES(?1,?2,?3,?4,?5,?6,?7,?3) ON CONFLICT(id) DO UPDATE SET hanzi=excluded.hanzi,pinyin=excluded.pinyin,spoken_text=excluded.spoken_text", turso::params![id,capture,entry.chinese.as_str(),entry.pinyin.as_str(),script,crate::notebook::normalize(&entry.chinese),origin])?;
        let translation = format!("{id}:{language}");
        self.execute("INSERT INTO translations VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET text=excluded.text,uncertainty_json=excluded.uncertainty_json", turso::params![translation.as_str(),id,language,entry.translation.as_str(),serde_json::to_string(&entry.uncertainty)?])?;
        self.execute(
            "DELETE FROM word_groups WHERE translation_id=?1",
            [translation.as_str()],
        )?;
        for (i, w) in entry.segments.iter().enumerate() {
            self.execute(
                "INSERT INTO word_groups VALUES(?1,?2,?3,?4,?5)",
                turso::params![
                    translation.as_str(),
                    i as i64,
                    w.chinese.as_str(),
                    w.pinyin.as_str(),
                    (!w.translation.is_empty()).then_some(w.translation.as_str())
                ],
            )?;
        }
        self.execute(
            "DELETE FROM vocabulary_items WHERE translation_id=?1",
            [translation.as_str()],
        )?;
        for (i, w) in entry.vocabulary.iter().enumerate() {
            self.execute(
                "INSERT INTO vocabulary_items VALUES(?1,?2,?3,?4,?5)",
                turso::params![
                    translation.as_str(),
                    i as i64,
                    w.chinese.as_str(),
                    w.pinyin.as_str(),
                    w.translation.as_str()
                ],
            )?;
        }
        Ok(translation)
    }
    pub fn entry(&self, translation: &str) -> Result<Option<Entry>> {
        let row = self.query("SELECT hanzi,pinyin,text,uncertainty_json FROM translations JOIN phrases ON phrases.id=phrase_id WHERE translations.id=?1", [translation], |r| Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<String>(2)?,r.get::<String>(3)?)))?.pop();
        let Some((chinese, pinyin, translation_text, notes)) = row else {
            return Ok(None);
        };
        let segments = self.query("SELECT hanzi,pinyin,meaning FROM word_groups WHERE translation_id=?1 ORDER BY position", [translation], |r| Ok(storage::AlignedWord {chinese:r.get(0)?,pinyin:r.get(1)?,translation:r.get::<Option<String>>(2)?.unwrap_or_default()}))?;
        let vocabulary = self.query("SELECT hanzi,pinyin,meaning FROM vocabulary_items WHERE translation_id=?1 ORDER BY position", [translation], |r| Ok(storage::Word {chinese:r.get(0)?,pinyin:r.get(1)?,translation:r.get(2)?}))?;
        Ok(Some(Entry {
            chinese,
            pinyin,
            translation: translation_text,
            segments,
            vocabulary,
            uncertainty: serde_json::from_str(&notes)?,
        }))
    }
    pub fn clips(&self) -> Result<Vec<Clip>> {
        let rows = self.query("SELECT captures.id,audio_path,export_path,target_language,chinese_script,created_at,phase,transcript,raw_transcript,error FROM captures JOIN notebooks ON notebooks.id=notebook_id ORDER BY created_at,captures.rowid", (), |r| Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<String>(2)?,r.get::<String>(3)?,r.get::<String>(4)?,r.get::<i64>(5)?,r.get::<String>(6)?,r.get::<String>(7)?,r.get::<Option<String>>(8)?,r.get::<Option<String>>(9)?)))?;
        rows.into_iter()
            .map(
                |(
                    id,
                    audio,
                    notebook,
                    language,
                    script,
                    created,
                    phase,
                    transcript,
                    raw_transcript,
                    error,
                )| {
                    let entry = self.entry(&format!("{id}:{language}"))?;
                    Ok(Clip {
                        id,
                        audio: self.resolve(audio),
                        notebook: self.resolve(notebook),
                        language,
                        chinese_script: if script == "traditional" {
                            ChineseScript::Traditional
                        } else {
                            ChineseScript::Simplified
                        },
                        created: created as u64,
                        phase: serde_json::from_value(serde_json::Value::String(phase))?,
                        transcript,
                        raw_transcript,
                        error,
                        entry,
                    })
                },
            )
            .collect()
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            self.query("PRAGMA integrity_check", (), |r| r.get::<String>(0))? == ["ok"],
            "Intégrité de la base invalide"
        );
        ensure!(
            self.query("PRAGMA foreign_key_check", (), |_| Ok(()))?
                .is_empty(),
            "Références SQL invalides"
        );
        Ok(())
    }
}
