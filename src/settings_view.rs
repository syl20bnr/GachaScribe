//! The settings page, and how Whisper gets installed.
use crate::{
    design::{GOLD, card, column, ink, muted, percent, row, stretch, title},
    inference::{WhisperState, protocol::DEFAULT_MODEL},
    main_view::setting,
    script::ChineseScript,
    ui::{Application, Message},
};
use ueye::core::theme::Emphasis;
use ueye::{prelude::*, primitives as p};

/// How wide the tabs and their card grow: a slider stays short enough to aim at.
const WIDEST: f32 = 640.0;

/// The tabs of the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Capture,
    Transcription,
    Translation,
    Subtitles,
    Notebook,
    About,
}
impl Section {
    const ALL: [Self; 6] = [
        Self::Capture,
        Self::Transcription,
        Self::Translation,
        Self::Subtitles,
        Self::Notebook,
        Self::About,
    ];
    fn key(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::Transcription => "transcription",
            Self::Translation => "translation",
            Self::Subtitles => "subtitles",
            Self::Notebook => "notebook",
            Self::About => "about",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Capture => "Capture",
            Self::Transcription => "Transcription",
            Self::Translation => "Traduction",
            Self::Subtitles => "Sous-titres",
            Self::Notebook => "Carnet",
            Self::About => "À propos",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.key() == key)
    }
}

pub fn view(app: &Application) -> Element<Message> {
    let content = match app.section {
        Section::Capture => capture(app),
        Section::Transcription => whisper(app),
        Section::Translation => chatgpt(app),
        Section::Subtitles => subtitles(app),
        Section::Notebook => notebook(),
        Section::About => crate::update_view::about(app),
    };
    Tabs::new(
        "settings",
        Section::ALL.map(|section| Tab::new(section.key(), section.label())),
    )
    .label("Réglages")
    .selected(app.section.key())
    .on_select(|key| Message::Settings(Section::from_key(key.as_str()).unwrap_or_default()))
    .layout(
        column()
            .gap(16.0)
            .max_width(WIDEST)
            .child(TabList::new().bordered(false))
            .child(content),
    )
    .into()
}
fn capture(app: &Application) -> Element<Message> {
    let applied = app.config.hotkey == app.hotkey_requested;
    card(
        column()
            .gap(18.0)
            .child(setting(
                "Raccourci global",
                "Un appui démarre, le suivant arrête. Il marche aussi quand le jeu est au premier plan.",
                row()
                    .width(p::Length::Fill(1.0))
                    .gap(8.0)
                    .child(
                        TextField::new("global-hotkey", app.config.hotkey.clone())
                            .label("Raccourci global")
                            .label_visible(false)
                            .on_input(Message::Hotkey),
                    )
                    .child(
                        Button::new("Appliquer")
                            .disabled(applied)
                            .on_press(Message::SaveSettings),
                    ),
            ))
            .child(setting(
                "Volume des signaux",
                "Le court son de début et de fin. À zéro, il est muet.",
                percent(
                    "cue-volume",
                    "Volume des signaux",
                    app.config.cue_volume,
                    Message::CueVolume,
                )
                .label_visible(false),
            ))
            .child(muted(
                "Seul le son que joue l’ordinateur est enregistré, jamais le microphone.",
            )),
    )
    .into()
}
fn whisper(app: &Application) -> Element<Message> {
    let models = Choices::new([
        ("whisper-large-v3-turbo-f16", "Turbo", "Le plus juste"),
        ("whisper-small-f16", "Small", "Plus léger"),
        ("whisper-base-f16", "Base", "Rapide"),
        ("whisper-tiny-f16", "Tiny", "Minimal"),
    ]);
    card(
        column()
            .gap(18.0)
            .child(setting(
                "Modèle Whisper",
                models.about(app.config.whisper()),
                models.control("whisper-model", app.config.whisper(), Message::Whisper),
            ))
            .child(whisper_install(app))
            .child(setting(
                "Écriture chinoise",
                "Pour les prochaines captures. Le texte d’origine est conservé.",
                SegmentedControl::new(
                    "chinese-script",
                    [
                        Choice::new("simplified", "简 Simplifié"),
                        Choice::new("traditional", "繁 Traditionnel"),
                    ],
                )
                .selected(app.config.chinese_script.key())
                .on_select(|key| {
                    Message::ChineseScript(if key.as_str() == "traditional" {
                        ChineseScript::Traditional
                    } else {
                        ChineseScript::Simplified
                    })
                }),
            )),
    )
    .into()
}
/// The Whisper models to choose from: key, name, what sets it apart.
struct Choices([(&'static str, &'static str, &'static str); 4]);
impl Choices {
    fn new(models: [(&'static str, &'static str, &'static str); 4]) -> Self {
        Self(models)
    }
    fn about(&self, chosen: &str) -> &'static str {
        match self.0.iter().find(|(key, ..)| *key == chosen) {
            Some((DEFAULT_MODEL, ..)) => {
                "Le plus juste, recommandé. Tout se passe sur cet ordinateur, et la mémoire de la carte graphique est rendue après chaque file."
            }
            Some((_, _, "Plus léger")) => "Plus léger que Turbo, un peu moins juste.",
            _ => "Rapide, mais se trompe souvent sur des voix de jeu.",
        }
    }
    fn control(
        &self,
        key: &'static str,
        chosen: &str,
        message: fn(String) -> Message,
    ) -> SegmentedControl<Message> {
        SegmentedControl::new(key, self.0.map(|(key, name, _)| Choice::new(key, name)))
            .selected(chosen)
            .on_select(move |key| message(key.as_str().into()))
    }
}
fn gigabytes(bytes: u64) -> String {
    format!("{:.2} Go", bytes as f64 / 1e9).replace('.', ",")
}
/// Where Whisper's install stands, and what to do next.
pub fn whisper_install(app: &Application) -> Element<Message> {
    let cancel = || {
        Button::new("Annuler")
            .emphasis(Emphasis::Ghost)
            .size(Size::Sm)
            .on_press(Message::CancelInstall)
    };
    let line = |icon, name: &str, about: String| {
        row()
            .width(p::Length::Fill(1.0))
            .gap(12.0)
            .child(
                IconView::decorative(icon)
                    .size_points(22.0)
                    .intent(Intent::Primary),
            )
            .child(
                column()
                    .fill(1.0)
                    .gap(2.0)
                    .child(p::Label::new(name).size(15.0).weight(Weight::Medium))
                    .child(muted(about)),
            )
    };
    match &app.state.whisper {
        WhisperState::Missing { problem } => line(
            Icon::Download,
            "Installer Whisper",
            problem.clone().unwrap_or_else(|| {
                "Il écrit ce que disent les personnages. Une connexion à Tracel Console, puis un téléchargement, une seule fois.".into()
            }),
        )
        .child(
            Button::new(if problem.is_some() {
                "Réessayer"
            } else {
                "Installer"
            })
            .intent(Intent::Primary)
            .on_press(Message::InstallWhisper),
        )
        .into(),
        WhisperState::Connecting => line(
            Icon::Download,
            "Installation de Whisper",
            "Connexion à Tracel Console…".into(),
        )
        .child(cancel())
        .into(),
        WhisperState::SigningIn { code, url } => column()
            .gap(14.0)
            .child(
                line(
                    Icon::Key,
                    "Confirmez la connexion",
                    "Ouvrez la page de Tracel Console et vérifiez qu’elle montre ce code.".into(),
                )
                .child(cancel()),
            )
            .child(
                row()
                    .width(p::Length::Fill(1.0))
                    .gap(12.0)
                    .child(
                        p::Label::new(code)
                            .size(28.0)
                            .family(FontRole::Mono)
                            .weight(Weight::Semibold)
                            .color(ink(GOLD))
                            .selectable(true),
                    )
                    .child(stretch())
                    .child(
                        Button::new("Ouvrir la page")
                            .trailing_icon(Icon::ExternalLink)
                            .intent(Intent::Primary)
                            .on_press(Message::OpenLink(url.clone())),
                    ),
            )
            .into(),
        WhisperState::Pulling { done, total } => {
            let share = (*total > 0).then(|| *done as f32 / *total as f32);
            column()
                .gap(12.0)
                .child(
                    line(
                        Icon::Download,
                        "Téléchargement de Whisper",
                        match total {
                            0 => gigabytes(*done),
                            total => format!("{} sur {}", gigabytes(*done), gigabytes(*total)),
                        },
                    )
                    .child(cancel()),
                )
                .child(ProgressBar::new(share.unwrap_or(0.0)).intent(Intent::Primary))
                .into()
        }
        WhisperState::Asleep | WhisperState::Ready { .. } => line(
            Icon::Check,
            "Installé",
            match &app.state.whisper {
                WhisperState::Ready { device } => format!("Chargé sur {device}"),
                _ => "Il se charge quand une réplique l’attend.".into(),
            },
        )
        .into(),
        WhisperState::Loading { .. } | WhisperState::Tuning => line(
            Icon::Zap,
            "Whisper se prépare",
            "La toute première fois, ses calculs sont compilés pour votre carte graphique : cela peut prendre quelques minutes.".into(),
        )
        .into(),
    }
}
fn chatgpt(app: &Application) -> Element<Message> {
    let (label, intent) = if app.connected {
        ("Connecté", Intent::Positive)
    } else {
        ("Non connecté", Intent::Neutral)
    };
    let mut body = column()
        .gap(14.0)
        .child(
            row()
                .width(p::Length::Fill(1.0))
                .child(title("Traduction par ChatGPT"))
                .child(stretch())
                .child(Badge::new(label).intent(intent).size(Size::Sm)),
        )
        .child(muted(
            "Votre forfait ChatGPT traduit le texte transcrit. Le son, lui, ne quitte pas cet ordinateur.",
        ));
    if app.connected {
        if app.models.is_empty() {
            body = body.child(
                p::Label::new(match app.config.inference_model.as_str() {
                    "" => "Aucun modèle choisi".to_string(),
                    model => format!("Modèle : {model}"),
                })
                .size(14.0),
            );
        } else {
            let mut models = column().gap(4.0);
            for (slug, name) in &app.models {
                models = models.child(
                    NavItem::new(name)
                        .key(format!("model-{slug}"))
                        .size(Size::Sm)
                        .selected(*slug == app.config.inference_model)
                        .on_press(Message::SelectModel(slug.clone())),
                );
            }
            body = body.child(models);
        }
        body = body.child(
            row()
                .gap(8.0)
                .child(
                    Button::new("Choisir un modèle")
                        .emphasis(Emphasis::Soft)
                        .size(Size::Sm)
                        .disabled(app.auth_busy)
                        .on_press(Message::RefreshModels),
                )
                .child(
                    Button::new("Déconnecter")
                        .emphasis(Emphasis::Ghost)
                        .size(Size::Sm)
                        .disabled(app.auth_busy)
                        .on_press(Message::SignOut),
                ),
        );
    } else {
        body = body.child(
            Button::new("Continuer avec ChatGPT")
                .loading(app.auth_busy)
                .disabled(app.auth_busy)
                .on_press(Message::SignIn),
        );
    }
    card(body).into()
}
fn subtitles(app: &Application) -> Element<Message> {
    card(
        column()
            .gap(18.0)
            .child(
                row()
                    .width(p::Length::Fill(1.0))
                    .child(title("Barre de sous-titres"))
                    .child(stretch())
                    .child(Kbd::chord(["Ctrl", "F9"]).size(Size::Sm)),
            )
            .child(setting(
                "Opacité du fond",
                "Le texte garde son contour : il reste lisible sans fond.",
                percent(
                    "settings-bar-opacity",
                    "Opacité du fond",
                    app.desktop.bar_opacity,
                    Message::BarOpacity,
                )
                .label_visible(false),
            ))
            .child(setting(
                "Position",
                "Sur l’écran de la fenêtre utilisée.",
                SegmentedControl::new(
                    "bar-position",
                    [Choice::new("top", "Haut"), Choice::new("bottom", "Bas")],
                )
                .selected(if app.desktop.bar_bottom {
                    "bottom"
                } else {
                    "top"
                })
                .on_select(|key| Message::BarDock(key.as_str() == "bottom")),
            )),
    )
    .into()
}
fn notebook() -> Element<Message> {
    card(
        column()
            .gap(14.0)
            .child(title("Exporter le carnet"))
            .child(muted(
                "Le carnet actif est écrit dans son fichier HTML, qui s’ouvre ensuite.",
            ))
            .child(
                Button::new("Exporter en HTML")
                    .icon(Icon::Upload)
                    .on_press(Message::ExportNotebook),
            ),
    )
    .into()
}
