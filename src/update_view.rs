//! Who made the application, and its new versions: a card in the settings, a
//! reminder in the sidebar, and the page that installs one.
use crate::{
    APP_NAME,
    design::{GOLD, card, column, fill, ink, muted, overline, row, stretch, title},
    settings_view::Section,
    ui::{Application, Message, Page},
    update::{Change, ChangeKind, RELEASES, REPOSITORY, Release, Status, VERSION},
};
use anyhow::Result;
use ueye::core::theme::{ColorRef, ColorRole, Emphasis};
use ueye::{prelude::*, primitives as p};

const AUTHOR: &str = "https://github.com/syl20bnr";

fn link(label: &str, url: &str) -> Button<Message> {
    Button::new(label)
        .trailing_icon(Icon::ExternalLink)
        .emphasis(Emphasis::Ghost)
        .size(Size::Sm)
        .on_press(Message::OpenLink(url.into()))
}
/// The settings' last card.
pub fn about(app: &Application) -> Element<Message> {
    let state = match &app.updates.status {
        Status::Available(release) => format!("La version {} est disponible.", release.version),
        _ => "Les nouvelles versions sont cherchées toutes les quatre heures.".into(),
    };
    let button = match app.updates.status {
        Status::Available(_) => Button::new("Voir la mise à jour")
            .icon(Icon::Download)
            .intent(Intent::Primary)
            .on_press(Message::Go(Page::Update)),
        _ => Button::new("Rechercher une mise à jour")
            .icon(Icon::Refresh)
            .on_press(Message::CheckUpdate),
    };
    card(
        column()
            .gap(14.0)
            .child(
                row()
                    .width(fill())
                    .child(title(format!("À propos de {APP_NAME}")))
                    .child(stretch())
                    .child(Badge::new(format!("v{VERSION}")).size(Size::Sm)),
            )
            .child(muted(state))
            .child(
                row()
                    .width(fill())
                    .gap(8.0)
                    .child(button)
                    .child(link("Code source", REPOSITORY)),
            )
            .child(author()),
    )
    .key("about")
    .into()
}
/// Who made it, with a link to their profile.
fn author() -> Element<Message> {
    let faint = ColorRef::Role(ColorRole::TextMuted);
    let logo = p::Icon::svg(include_bytes!("../assets/brand/github.svg").as_slice());
    let profile = p::Pressable::new(
        row()
            .gap(6.0)
            .child(logo.size(14.0).color(faint))
            .child(p::Label::new("syl20bnr").size(13.0).color(ink(GOLD))),
    )
    .key("author")
    .label("GitHub, syl20bnr")
    .tooltip(AUTHOR)
    .on_press(Message::OpenLink(AUTHOR.into()));
    row()
        .gap(10.0)
        .child(muted("Created by Sylvain Benner"))
        .child(profile)
        .into()
}
/// The sidebar's foot, which begins with a new version when there is one.
pub fn reminder(app: &Application) -> p::Stack<Message> {
    let foot = column().gap(10.0);
    let Some(release) = app.updates.offered() else {
        return foot;
    };
    foot.child(
        Button::new(format!("Version {} disponible", release.version))
            .key("update-reminder")
            .icon(Icon::Download)
            .intent(Intent::Primary)
            .emphasis(Emphasis::Soft)
            .size(Size::Sm)
            .full_width(true)
            .on_press(Message::Go(Page::Update)),
    )
}
pub fn view(app: &Application) -> Element<Message> {
    let status = &app.updates.status;
    let mut page = column().gap(16.0).child(card(state(status)));
    if let Status::Available(release) = status
        && !release.changes.is_empty()
    {
        page = page.child(card(changes(&release.changes)));
    }
    page.child(
        row()
            .width(fill())
            .child(
                Button::new("Retour aux réglages")
                    .icon(Icon::ArrowLeft)
                    .emphasis(Emphasis::Ghost)
                    .size(Size::Sm)
                    .on_press(Message::Settings(Section::About)),
            )
            .child(stretch())
            .child(link("Toutes les versions sur GitHub", RELEASES)),
    )
    .into()
}
fn state(status: &Status) -> Element<Message> {
    let (icon, name, about) = match status {
        Status::Idle => (
            Icon::Info,
            format!("Version {VERSION}"),
            "Aucune recherche n’a encore abouti.".into(),
        ),
        Status::Checking => (
            Icon::Refresh,
            "Recherche en cours…".into(),
            "La dernière version publiée sur GitHub est comparée à celle-ci.".into(),
        ),
        Status::Current => (
            Icon::Check,
            format!("{APP_NAME} est à jour"),
            format!("La version {VERSION} est la dernière publiée."),
        ),
        Status::Available(release) => (
            Icon::Download,
            format!("Version {} disponible", release.version),
            release.obstacle.clone().unwrap_or_else(|| {
                format!(
                    "Vous avez la {VERSION}. {APP_NAME} redémarre une fois la nouvelle installée ; vos données restent en place."
                )
            }),
        ),
        Status::Installing => (
            Icon::Download,
            "Mise à jour en cours…".into(),
            format!(
                "La nouvelle version est téléchargée et vérifiée, puis {APP_NAME} redémarre tout seul."
            ),
        ),
        Status::Failed(error) => (
            Icon::Warning,
            "La mise à jour n’a pas abouti".into(),
            error.clone(),
        ),
    };
    let intent = match status {
        Status::Failed(_) => Intent::Warning,
        Status::Current => Intent::Positive,
        _ => Intent::Primary,
    };
    let mut state = column().gap(16.0).child(
        row()
            .width(fill())
            .gap(14.0)
            .child(IconView::decorative(icon).size_points(26.0).intent(intent))
            .child(
                column()
                    .fill(1.0)
                    .gap(4.0)
                    .child(title(name))
                    .child(muted(about)),
            ),
    );
    let again = || {
        Button::new("Rechercher à nouveau")
            .icon(Icon::Refresh)
            .on_press(Message::CheckUpdate)
    };
    match status {
        Status::Checking | Status::Installing => {
            state = state.child(
                ProgressBar::new(None)
                    .bounce(true)
                    .show_value(false)
                    .intent(Intent::Primary),
            );
        }
        Status::Available(release) => {
            let later = Button::new("Plus tard")
                .emphasis(Emphasis::Ghost)
                .on_press(Message::DismissUpdate);
            let next = if release.obstacle.is_none() {
                Button::new("Mettre à jour et redémarrer")
                    .icon(Icon::Download)
                    .intent(Intent::Primary)
                    .on_press(Message::InstallUpdate)
            } else {
                link("Télécharger", RELEASES).emphasis(Emphasis::Soft)
            };
            state = state.child(row().gap(8.0).child(next).child(later));
        }
        Status::Idle | Status::Current | Status::Failed(_) => {
            state = state.child(row().child(again()));
        }
    }
    state.into()
}
fn changes(changes: &[Change]) -> Element<Message> {
    let mut notes = column().gap(16.0).child(title("Ce qui change"));
    for kind in ChangeKind::ALL {
        let mut group = column().gap(6.0).child(overline(kind.title()));
        let mut any = false;
        for change in changes.iter().filter(|change| change.kind == kind) {
            any = true;
            group = group.child(p::Label::new(&change.summary).size(14.0));
        }
        if any {
            notes = notes.child(group);
        }
    }
    notes.into()
}
/// The status a preview shows.
///
/// # Errors
///
/// `kind` names none.
pub fn preview(kind: &str) -> Result<Status> {
    let release = |obstacle: Option<&str>| {
        let change = |kind, summary: &str| Change {
            kind,
            summary: summary.into(),
        };
        Release {
            version: "1.0.0".into(),
            changes: vec![
                change(ChangeKind::Feature, "GachaScribe sur macOS et Linux"),
                change(ChangeKind::Fix, "La barre suit l’écran du jeu"),
            ],
            obstacle: obstacle.map(String::from),
        }
    };
    Ok(match kind {
        "checking" => Status::Checking,
        "current" => Status::Current,
        "available" => Status::Available(release(None)),
        "obstacle" => Status::Available(release(Some(
            "Le dossier de l’application est protégé en écriture",
        ))),
        "installing" => Status::Installing,
        "failed" => Status::Failed("GitHub ne répond pas".into()),
        _ => anyhow::bail!("État de mise à jour inconnu : {kind}"),
    })
}
