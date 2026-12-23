use crate::storage::Clip;
use anyhow::{Context, Result, bail};
use std::{fs, path::Path};

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
pub fn ensure(path: &Path) -> Result<()> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // create_new protects a notebook another instance creates at this moment.
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        file.write_all(include_str!("../assets/notebook-template.html").as_bytes())?;
        file.sync_all()?;
    }
    Ok(())
}
pub fn seed_reference(path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    file.write_all(include_bytes!("../assets/vocabulaire_chinois_NTE.html"))?;
    file.sync_all()?;
    Ok(())
}
pub fn import(source: &Path, destination: &Path) -> Result<()> {
    let bytes = fs::read(source)?;
    let text = std::str::from_utf8(&bytes).context("Le carnet doit être en UTF-8")?;
    if !text.to_lowercase().contains("</body>") {
        bail!("Ce fichier ne contient pas de document HTML complet");
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    use std::io::Write;
    let mut output = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(destination)?;
    output.write_all(&bytes)?;
    output.sync_all()?;
    Ok(())
}

/// Appends an isolated card; all historic HTML and uncertainty notes remain byte-identical.
pub fn append(root: &Path, clip: &Clip) -> Result<bool> {
    crate::database::initialize(root, None)?;
    let added = crate::database::with(root, |s| s.transaction(|| s.append(clip)))?;
    // The membership is committed first. Export failure cannot lose the entry;
    // a retry re-exports it without inserting a second membership.
    crate::database::with(root, |s| s.export(&clip.notebook))?;
    Ok(added)
}
pub(crate) fn render_card(clip: &Clip) -> Result<String> {
    let entry = clip.entry.as_ref().context("Enrichissement absent")?;
    let key = normalize(&entry.chinese);
    let marker = format!("data-capture-id=\"{}\"", clip.id);
    let dedup = format!("data-phrase-key=\"{}\"", escape(&key));
    let audio = url::Url::from_file_path(&clip.audio)
        .map_err(|_| anyhow::anyhow!("Chemin audio invalide"))?;
    let words = entry.vocabulary.iter().map(|w| format!(
        "<span class=\"lc-word\" tabindex=\"0\">{}<span role=\"tooltip\">{} · {}</span></span>",
        escape(&w.chinese), escape(&w.pinyin), escape(&w.translation))).collect::<Vec<_>>().join(" ");
    let notes = entry
        .uncertainty
        .iter()
        .map(|n| format!("<li>{}</li>", escape(n)))
        .collect::<String>();
    let card = format!(
        r#"
<article class="lc-card" {marker} {dedup} lang="{script_tag}">
<div class="lc-kicker">CAPTURE · {language} · {created}</div>
<h2>{chinese}</h2><p class="lc-pinyin">{pinyin}</p>
<p lang="{language}">{translation}</p><div class="lc-words">{words}</div>
<p><button type="button" data-text="{chinese}" data-rate="1" onclick="lcSpeak(this)">Écouter</button>
<button type="button" data-text="{chinese}" data-rate="0.65" onclick="lcSpeak(this)">Lentement</button></p>
<audio controls preload="none" src="{audio}"></audio>
<details><summary>Source et incertitudes</summary><p>Transcription brute (Whisper) : {transcript}</p>
<ul>{notes}</ul><p>Capture {id} · original audio conservé.</p></details></article>
"#,
        marker = marker,
        dedup = dedup,
        language = escape(&clip.language),
        script_tag = clip.chinese_script.tag(),
        created = clip.created,
        chinese = escape(&entry.chinese),
        pinyin = escape(&entry.pinyin),
        translation = escape(&entry.translation),
        transcript = escape(clip.raw_transcript.as_deref().unwrap_or(&clip.transcript)),
        id = escape(&clip.id)
    );
    Ok(card)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{Entry, Settings};
    #[test]
    fn import_append_escape_deduplicate_and_preserve_uncertainty() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("original.html");
        fs::write(
            &source,
            "<html><body><p>Historique : mot incertain ?</p></body></html>",
        )
        .unwrap();
        let settings = Settings::new(dir.path());
        import(&source, &settings.notebook).unwrap();
        let mut clip = Clip::new(dir.path(), &settings);
        clip.entry = Some(Entry {
            chinese: "你好！".into(),
            pinyin: "nǐ hǎo".into(),
            translation: "<script>bad</script>".into(),
            vocabulary: vec![],
            segments: vec![],
            uncertainty: vec!["À vérifier".into()],
        });
        assert!(append(dir.path(), &clip).unwrap());
        assert!(!append(dir.path(), &clip).unwrap());
        let html = fs::read_to_string(&settings.notebook).unwrap();
        assert!(html.contains("Historique : mot incertain ?"));
        assert!(html.contains("&lt;script&gt;bad&lt;/script&gt;"));
        assert_eq!(
            fs::read_to_string(source).unwrap(),
            "<html><body><p>Historique : mot incertain ?</p></body></html>"
        );
        clip.id = uuid::Uuid::new_v4().to_string();
        assert!(!append(dir.path(), &clip).unwrap());
    }
    #[test]
    fn reference_copy_preserves_all_twenty_historic_entries_and_notes() {
        let temp = tempfile::tempdir().unwrap();
        let settings = Settings::new(temp.path());
        seed_reference(&settings.notebook).unwrap();
        let original = include_str!("../assets/vocabulaire_chinois_NTE.html");
        assert_eq!(fs::read(&settings.notebook).unwrap(), original.as_bytes());
        assert_eq!(original.matches("<article class=\"phrase\"").count(), 20);
        let mut clip = Clip::new(temp.path(), &settings);
        clip.entry = Some(Entry {
            chinese: "这是一句新的话。".into(),
            pinyin: "zhè shì yí jù xīn de huà".into(),
            translation: "Une nouvelle phrase.".into(),
            vocabulary: vec![],
            segments: vec![],
            uncertainty: vec!["Transcription à vérifier à l’écoute.".into()],
        });
        append(temp.path(), &clip).unwrap();
        let updated = fs::read_to_string(&settings.notebook).unwrap();
        let at = original.rfind("</main>").unwrap();
        assert!(updated.starts_with(&original[..at]));
        assert!(updated.ends_with(&original[at..]));
        assert_eq!(updated.matches("<article class=\"phrase\"").count(), 20);
        assert!(updated.contains("pas assez fiable pour être convertie en chinois sans inventer"));
        assert!(updated.contains("[陪你 : début incertain]"));
    }
}
