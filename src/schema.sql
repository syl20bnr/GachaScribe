CREATE TABLE notebooks (
 id TEXT PRIMARY KEY, name TEXT NOT NULL, export_path TEXT NOT NULL UNIQUE,
 base_html TEXT NOT NULL, export_hash TEXT, source_reference TEXT
);
CREATE TABLE captures (
 id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, audio_path TEXT NOT NULL,
 notebook_id TEXT NOT NULL REFERENCES notebooks(id), target_language TEXT NOT NULL,
 chinese_script TEXT NOT NULL CHECK(chinese_script IN ('simplified','traditional')),
 raw_transcript TEXT, transcript TEXT NOT NULL,
 phase TEXT NOT NULL CHECK(phase IN ('Queued','Transcribing','Enriching','Ready','Duplicate','Failed','Cancelled')),
 error TEXT
);
CREATE INDEX captures_queue ON captures(phase,created_at);
CREATE INDEX captures_notebook ON captures(notebook_id);
CREATE TABLE phrases (
 id TEXT PRIMARY KEY, capture_id TEXT UNIQUE REFERENCES captures(id),
 hanzi TEXT NOT NULL, pinyin TEXT NOT NULL, chinese_script TEXT,
 phrase_key TEXT NOT NULL, origin TEXT NOT NULL, spoken_text TEXT
);
CREATE TABLE translations (
 id TEXT PRIMARY KEY, phrase_id TEXT NOT NULL REFERENCES phrases(id),
 target_language TEXT NOT NULL, text TEXT NOT NULL, uncertainty_json TEXT NOT NULL,
 UNIQUE(phrase_id,target_language)
);
CREATE INDEX translations_phrase ON translations(phrase_id);
CREATE TABLE word_groups (
 translation_id TEXT NOT NULL REFERENCES translations(id), position INTEGER NOT NULL CHECK(position>=0),
 hanzi TEXT NOT NULL, pinyin TEXT NOT NULL, meaning TEXT,
 PRIMARY KEY(translation_id,position)
);
CREATE TABLE vocabulary_items (
 translation_id TEXT NOT NULL REFERENCES translations(id), position INTEGER NOT NULL CHECK(position>=0),
 hanzi TEXT NOT NULL, pinyin TEXT NOT NULL, meaning TEXT NOT NULL,
 PRIMARY KEY(translation_id,position)
);
CREATE TABLE notebook_entries (
 notebook_id TEXT NOT NULL REFERENCES notebooks(id), translation_id TEXT NOT NULL REFERENCES translations(id),
 position INTEGER NOT NULL CHECK(position>=0), dedup_key TEXT NOT NULL, embedded INTEGER NOT NULL CHECK(embedded IN(0,1)),
 PRIMARY KEY(notebook_id,translation_id), UNIQUE(notebook_id,dedup_key)
);
CREATE INDEX notebook_entries_order ON notebook_entries(notebook_id,position);
CREATE INDEX notebook_entries_translation ON notebook_entries(translation_id);
CREATE TABLE dictionary_entries (
 id TEXT PRIMARY KEY, hanzi TEXT NOT NULL, pinyin TEXT NOT NULL, meaning TEXT NOT NULL,
 target_language TEXT NOT NULL, hanzi_key TEXT NOT NULL, pinyin_key TEXT NOT NULL, meaning_key TEXT NOT NULL,
 UNIQUE(hanzi_key,pinyin_key,meaning_key,target_language)
);
CREATE TABLE dictionary_sources (
 dictionary_entry_id TEXT NOT NULL REFERENCES dictionary_entries(id), source_key TEXT NOT NULL,
 translation_id TEXT REFERENCES translations(id), clip_id TEXT NOT NULL,
 sentence TEXT NOT NULL, translation TEXT NOT NULL, audio_path TEXT NOT NULL, uncertainty_json TEXT NOT NULL,
 PRIMARY KEY(dictionary_entry_id,source_key)
);
CREATE INDEX dictionary_sources_translation ON dictionary_sources(translation_id);
CREATE TABLE preferences (
 id INTEGER PRIMARY KEY CHECK(id=1), active_notebook_id TEXT NOT NULL REFERENCES notebooks(id),
 target_language TEXT NOT NULL, chinese_script TEXT NOT NULL CHECK(chinese_script IN('simplified','traditional')),
 hotkey TEXT NOT NULL, cue_volume REAL NOT NULL CHECK(cue_volume>=0 AND cue_volume<=1), paused INTEGER NOT NULL CHECK(paused IN(0,1)),
 model_dir TEXT NOT NULL, preset TEXT NOT NULL, inference_model TEXT NOT NULL, host_id TEXT NOT NULL,
 mini INTEGER NOT NULL CHECK(mini IN(0,1)), bar_bottom INTEGER NOT NULL CHECK(bar_bottom IN(0,1)),
 bar_opacity REAL NOT NULL CHECK(bar_opacity>=0 AND bar_opacity<=1), topmost INTEGER NOT NULL CHECK(topmost IN(0,1)),
 full_x REAL, full_y REAL, full_width REAL NOT NULL CHECK(full_width>0), full_height REAL NOT NULL CHECK(full_height>0),
 mini_x REAL, mini_y REAL, mini_width REAL NOT NULL DEFAULT 1280 CHECK(mini_width>0), mini_height REAL NOT NULL DEFAULT 112 CHECK(mini_height>0),
 show_text INTEGER NOT NULL DEFAULT 1 CHECK(show_text IN(0,1)),
 dictionary_revision INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, checksum TEXT NOT NULL, applied_at INTEGER NOT NULL);
CREATE TABLE legacy_imports (source_path TEXT PRIMARY KEY, sha256 TEXT NOT NULL, status TEXT NOT NULL, detail TEXT NOT NULL);
