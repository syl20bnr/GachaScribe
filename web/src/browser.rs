//! Browser bindings: same-origin fetch and explicit speech actions only.
use crate::reader::{Message, Reader};
use gachascribe_domain::{Library, SaveWord};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc, time::Duration};
use ueye::core::{
    font::{
        FamilyName, FileWeight, FontBytes, FontFile, FontLibrary, FontSource, Typeface, WeightRange,
    },
    heading::Weight,
    primitives::{Color, ThemeMode},
};
use ueye::host::{EventFlow, NextFrame, WindowEvent, WindowRequest};
use ueye::prelude::*;
use wasm_bindgen::{JsCast, prelude::*};
type Reply = Result<(Library, Option<bool>), String>;
struct App {
    reader: Reader,
    token: String,
    pending: Rc<RefCell<Vec<Reply>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    fetching: bool,
    next: Duration,
    saves: VecDeque<SaveWord>,
}
impl App {
    fn fetch(&mut self, save: Option<SaveWord>) {
        if self.fetching {
            return;
        }
        self.fetching = true;
        let token = self.token.clone();
        let pending = self.pending.clone();
        let wake = self.wake.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let result = async {
                let added = if let Some(save) = save {
                    let response = request(
                        "/api/dictionary",
                        &token,
                        Some(serde_json::to_string(&save).map_err(|e| e.to_string())?),
                    )
                    .await?;
                    Some(
                        serde_json::from_str::<serde_json::Value>(&response)
                            .map_err(|e| e.to_string())?["added"]
                            .as_bool()
                            .unwrap_or(false),
                    )
                } else {
                    None
                };
                let library =
                    serde_json::from_str::<Library>(&request("/api/library", &token, None).await?)
                        .map_err(|e| e.to_string())?;
                Ok((library, added))
            }
            .await;
            pending.borrow_mut().push(result);
            wake();
        });
    }
}
impl Program for App {
    type Message = Message;
    fn update(&mut self, message: Message) {
        match message {
            Message::Save(phrase_id, position, vocabulary) => {
                if self.saves.len() < 128 {
                    self.saves.push_back(SaveWord {
                        phrase_id,
                        position,
                        vocabulary,
                    });
                    self.reader.notice = "Enregistrement…".into();
                }
            }
            Message::Speak(text, slow) => {
                if !text.trim().is_empty()
                    && let Err(e) = speak(&text, slow)
                {
                    self.reader.notice = e;
                }
            }
            Message::Reload => self.fetch(None),
            other => self.reader.update(other),
        }
    }
    fn view(&self) -> Element<Message> {
        self.reader.view()
    }
    fn window(&mut self, event: &WindowEvent, requests: &mut Vec<WindowRequest>) -> EventFlow {
        if matches!(event, WindowEvent::Opened) {
            let mut theme = ueye::core::ThemeConfig::default();
            theme.appearance.theme = ThemeMode::Dark;
            theme.appearance.primary = Color::from_rgb(241, 206, 142);
            theme.appearance.secondary = Some(Color::from_rgb(205, 186, 246));
            theme.appearance.show_powered_by = false;
            // The application's night, in `src/design.rs`.
            let night = &mut theme.theme.palettes.dark;
            night.background = Color::from_rgb(13, 14, 29);
            night.panel = Color::from_rgb(18, 19, 38);
            night.surface = Color::from_rgb(24, 25, 48);
            night.raised = Color::from_rgb(34, 35, 64);
            night.well = Color::from_rgb(10, 11, 23);
            night.border = Color::from_rgb(43, 44, 76);
            night.border_strong = Color::from_rgb(70, 69, 112);
            theme.theme.fonts.sans = Some(FamilyName::from_name("Gacha CJK"));
            requests.push(WindowRequest::Theme(Box::new(theme)));
            self.fetch(None);
        }
        let mut changed = false;
        for reply in self.pending.borrow_mut().drain(..) {
            self.fetching = false;
            changed = true;
            match reply {
                Ok((data, added)) => {
                    self.reader.replace(data);
                    self.reader.notice = match added {
                        Some(true) => "Ajouté au dictionnaire".into(),
                        Some(false) => "Déjà enregistré".into(),
                        None => String::new(),
                    };
                }
                Err(error) => self.reader.notice = error,
            }
        }
        if !self.fetching
            && let Some(save) = self.saves.pop_front()
        {
            self.fetch(Some(save));
        }
        if let WindowEvent::Frame(frame) = event {
            if frame.now >= self.next {
                self.next = frame.now + Duration::from_secs(3);
                self.fetch(None);
            }
            requests.push(WindowRequest::Frame(NextFrame::At(self.next)));
        }
        if changed {
            EventFlow::Consumed
        } else {
            EventFlow::Ignored
        }
    }
}
async fn request(path: &str, token: &str, body: Option<String>) -> Result<String, String> {
    let options = web_sys::RequestInit::new();
    options.set_method(if body.is_some() { "POST" } else { "GET" });
    options.set_mode(web_sys::RequestMode::SameOrigin);
    if let Some(body) = body {
        options.set_body(&JsValue::from_str(&body));
    }
    let req = web_sys::Request::new_with_str_and_init(path, &options).map_err(js_error)?;
    req.headers()
        .set("Authorization", &format!("Bearer {token}"))
        .map_err(js_error)?;
    req.headers()
        .set("Content-Type", "application/json")
        .map_err(js_error)?;
    let response = wasm_bindgen_futures::JsFuture::from(
        web_sys::window()
            .ok_or("Fenêtre indisponible")?
            .fetch_with_request(&req),
    )
    .await
    .map_err(js_error)?
    .dyn_into::<web_sys::Response>()
    .map_err(js_error)?;
    let text = wasm_bindgen_futures::JsFuture::from(response.text().map_err(js_error)?)
        .await
        .map_err(js_error)?
        .as_string()
        .unwrap_or_default();
    if !response.ok() {
        return Err(format!(
            "Accès local impossible ({}) : {text}",
            response.status()
        ));
    }
    Ok(text)
}
fn js_error(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}
fn speak(text: &str, slow: bool) -> Result<(), String> {
    let synth = web_sys::window()
        .ok_or("Fenêtre indisponible")?
        .speech_synthesis()
        .map_err(js_error)?;
    let utterance = web_sys::SpeechSynthesisUtterance::new_with_text(text).map_err(js_error)?;
    utterance.set_lang("zh-CN");
    utterance.set_rate(if slow { 0.65 } else { 1.0 });
    let voice = synth.get_voices().iter().filter_map(|v|v.dyn_into::<web_sys::SpeechSynthesisVoice>().ok())
        .filter(|v|matches!(v.lang().to_lowercase().as_str(),"zh-cn"|"zh-tw"|"zh-hans"|"zh-hant"|"cmn-hans-cn"|"cmn-hant-tw"))
        .min_by_key(|v|!matches!(v.lang().to_lowercase().as_str(),"zh-cn"|"zh-hans"|"cmn-hans-cn"))
        .ok_or("Aucune voix mandarine disponible. Activez une voix chinoise dans le navigateur ou le système, puis réessayez.")?;
    utterance.set_voice(Some(&voice));
    synth.cancel();
    synth.speak(&utterance);
    Ok(())
}
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    FontLibrary::register(Typeface {
        name: FamilyName::from_name("Gacha CJK"),
        files: vec![FontFile {
            source: FontSource::Embedded(FontBytes::from_static(include_bytes!(
                "../../assets/fonts/NotoSansSC.ttf"
            ))),
            index: 0,
            weight: FileWeight::Variable(WeightRange {
                lightest: Weight::Thin,
                heaviest: Weight::Black,
            }),
        }],
    });
    let token = web_sys::window()
        .ok_or_else(|| JsValue::from_str("window"))?
        .location()
        .hash()?
        .trim_start_matches('#')
        .to_owned();
    if token.len() != 32 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(JsValue::from_str(
            "Ouvrez les carnets depuis GachaScribe pour créer une session locale.",
        ));
    }
    ueye::host::run(
        move |start| {
            Ok(App {
                reader: Reader::default(),
                saves: Default::default(),
                token,
                pending: Default::default(),
                wake: Arc::new(move || start.waker.wake()),
                fetching: false,
                next: Duration::ZERO,
            })
        },
        ueye::host::WindowOptions {
            title: "GachaScribe".into(),
            canvas_id: "gachascribe".into(),
            page_readiness: true,
            renderer: ueye::host::WindowRenderer::Glow,
            ..Default::default()
        },
    )
    .map_err(|e| JsValue::from_str(&e.to_string()))
}
