//! Écran de chargement de la page (phase 180) : connexion, arrivée du monde, puis images et
//! modèles. Mêmes réglages (`loading.toml`) et même écran que sur PC ; les durées du chargement
//! précédent sont gardées par le navigateur. La musique d'attente n'est pas jouée : une page n'a
//! pas droit au son avant un geste du joueur.

use std::cell::RefCell;
use std::rc::Rc;

use glam::Vec2;
use se_i18n::{LocaleFile, Translator, engine_translator};
use se_loading::{
    Answer, CONFIG_FILE, Failure, FailureKind, Loading, LoadingConfig, LoadingView, OnMissing,
    Timings, Unit, Wait, steps,
};
use se_ui::{DEFAULT_FONT, DEFAULT_VIRTUAL_HEIGHT, FALLBACK_FONTS, Font, UiInput};

use crate::SessionState;
use crate::canvas::{Files, fetch_bytes};

/// Place des durées dans la mémoire du site.
const TIMINGS_KEY: &str = "se-chargement";
/// Calme (s) après le dernier fichier : le monde n'en demande pas d'autre.
const QUIET: f64 = 0.4;
/// Un monde sans personnage ni objet commence quand même après ce délai (s).
const EMPTY_WORLD: f64 = 4.0;
/// Coupure (s) avant de la dire : la page retente sans cesse derrière.
const SILENT_CUT: f64 = 8.0;
/// Plus court, l'écran ne ferait que clignoter (s).
const NOT_WORTH: f64 = 0.25;

type Inbox = Rc<RefCell<Vec<(String, Result<Vec<u8>, String>)>>>;

/// Ce que la page sait à cette image.
pub(crate) struct Now<'a> {
    pub state: &'a SessionState,
    /// Le joueur a son personnage, ou le monde a des objets.
    pub world: (bool, bool),
    pub files: Files,
    pub size: (u32, u32),
}

/// Chargement de la page, du lien ouvert à la première image du jeu.
pub(crate) struct LoadingPage {
    base: String,
    inbox: Inbox,
    /// Fichiers demandés, pas encore reçus.
    awaited: usize,
    config: LoadingConfig,
    font: Option<Font>,
    fallbacks: bool,
    tr: Translator,
    name: String,
    address: String,
    timings: Timings,
    loading: Loading,
    /// Le monde est là depuis ce temps, plus aucun fichier n'arrive depuis ce temps (s).
    here: f64,
    quiet: f64,
    cut: f64,
    accepted: bool,
    over: bool,
    /// Mesure automatique : personne ne répondra.
    automatic: bool,
    input: UiInput,
    pub messages: Vec<String>,
    /// Le projet a la vraie échelle de lumière (phase 186).
    pub real_light: bool,
}

impl LoadingPage {
    /// `base` : dossier des assets ; `address` : serveur, tel que montré au joueur.
    pub fn new(base: &str, name: String, address: String, automatic: bool) -> Result<Self, String> {
        let window = web_sys::window();
        let language = window.as_ref().and_then(|w| w.navigator().language());
        let language = language.unwrap_or_else(|| "en".to_owned());
        let codes: Vec<String> = se_i18n::SUPPORTED_LANGUAGES
            .iter()
            .map(|l| l.code.to_owned())
            .collect();
        let short = language.split('-').next().unwrap_or("en");
        let code = (codes.iter())
            .find(|c| c.eq_ignore_ascii_case(&language))
            .or_else(|| codes.iter().find(|c| c.split('-').next() == Some(short)));
        let tr = engine_translator(code.map_or("en", String::as_str)).map_err(|e| e.to_string())?;
        let timings = crate::browser::settings()
            .and_then(|s| s.get_item(TIMINGS_KEY).ok().flatten())
            .and_then(|text| Timings::parse(&text))
            .unwrap_or_default();
        let key = format!("online:{address}");
        let guide = timings.guide(&key, "");
        let known = [steps::CONNECT, steps::SCENE, steps::MODELS];
        let mut page = Self {
            base: base.to_owned(),
            inbox: Inbox::default(),
            awaited: 0,
            config: LoadingConfig::default(),
            font: None,
            fallbacks: false,
            tr,
            name,
            address,
            loading: Loading::begin(&key, guide, &known),
            timings,
            here: 0.0,
            quiet: 0.0,
            cut: 0.0,
            accepted: false,
            over: false,
            automatic,
            input: UiInput::default(),
            messages: Vec::new(),
            real_light: false,
        };
        page.loading.start(steps::CONNECT);
        page.ask(CONFIG_FILE);
        page.ask(se_ecs::RENDER_FILE);
        page.ask(DEFAULT_FONT);
        Ok(page)
    }

    fn ask(&mut self, path: &str) {
        self.awaited += 1;
        let url = format!("{}{path}", self.base);
        let (inbox, path) = (self.inbox.clone(), path.to_owned());
        wasm_bindgen_futures::spawn_local(async move {
            let content = fetch_bytes(&url).await;
            inbox.borrow_mut().push((path, content));
        });
    }

    fn receive(&mut self) {
        let received: Vec<_> = self.inbox.borrow_mut().drain(..).collect();
        for (path, content) in received {
            self.awaited -= 1;
            let bytes = match content {
                Ok(bytes) => bytes,
                // Facultatif : l'écran du moteur, sans traduction du jeu.
                Err(_) if !path.ends_with(".ttf") => continue,
                Err(e) => {
                    self.messages.push(format!("écran de chargement : {e}"));
                    continue;
                }
            };
            if let Err(e) = self.read(&path, bytes) {
                self.messages.push(format!("écran de chargement : {e}"));
            }
        }
        // Une langue dont les lettres manquent à la police principale.
        if let Some(font) = &self.font
            && !self.fallbacks
            && !font
                .missing_glyphs(&self.tr.t("engine.loading.title"))
                .is_empty()
        {
            self.fallbacks = true;
            FALLBACK_FONTS.iter().for_each(|file| self.ask(file));
        }
    }

    fn read(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), String> {
        if path.ends_with(".ttf") {
            let font = Font::from_bytes(bytes, path).map_err(|e| e.to_string())?;
            self.font = Some(match self.font.take() {
                Some(known) => known.with_fallback(&font),
                None => font,
            });
            return Ok(());
        }
        let text = String::from_utf8(bytes).map_err(|e| format!("{path} : {e}"))?;
        if path == CONFIG_FILE {
            self.config = LoadingConfig::parse(&text, path).map_err(|e| e.to_string())?;
            let own = self.config.title.iter().chain(&self.config.tips);
            if own.into_iter().any(|text| text.starts_with('@')) {
                self.ask(&format!("i18n/{}.json", self.tr.language()));
            }
            return Ok(());
        }
        if path == se_ecs::RENDER_FILE {
            let scale = se_ecs::ProjectRender::from_toml(&text)?.light_scale;
            self.real_light = scale == Some(se_ecs::LightScaleMode::Real);
            return Ok(());
        }
        let locale: LocaleFile =
            serde_json::from_str(&text).map_err(|e| format!("{path} : {e}"))?;
        let language = self.tr.language().to_owned();
        let mut own = Translator::new(vec![locale], &language).map_err(|e| e.to_string())?;
        own.merge_missing(&self.tr);
        self.tr = own;
        Ok(())
    }

    /// Le jeu est caché : ses touches et ses écrans attendent.
    pub fn covers(&self) -> bool {
        !self.over
    }

    /// État, pour les tests et la console.
    pub fn snapshot(&self) -> serde_json::Value {
        self.loading.snapshot()
    }

    /// Touche pressée.
    pub fn key(&mut self, code: &str) {
        match code {
            "Enter" | "NumpadEnter" | "Space" => self.input.accept = true,
            "ArrowUp" => self.input.up = true,
            "ArrowDown" => self.input.down = true,
            "ArrowLeft" => self.input.left = true,
            "ArrowRight" | "Tab" => self.input.right = true,
            _ => {}
        }
    }

    /// Souris ou doigt en `at` (de 0 à 1 dans l'image).
    pub fn pointer(&mut self, at: Vec2, pressed: bool, size: (u32, u32)) {
        if !self.input.click {
            self.input.pointer = Some(at * ui_size(size));
        }
        self.input.click |= pressed;
    }

    fn work(&mut self, now: &Now<'_>, seconds: f64) {
        let loading = &mut self.loading;
        match now.state {
            SessionState::Connecting => return,
            SessionState::Connected => {
                self.cut = 0.0;
                if matches!(
                    loading.failure().map(|f| &f.kind),
                    Some(FailureKind::Unreachable { .. })
                ) {
                    // Le serveur a répondu à un nouvel essai.
                    loading.resume();
                }
                loading.finish(steps::CONNECT);
            }
            SessionState::Rejected(reason) => {
                if loading.failure().is_none() {
                    loading.fail(failure(
                        steps::CONNECT,
                        FailureKind::Other,
                        reason.clone(),
                        false,
                    ));
                }
                return;
            }
            SessionState::Disconnected(reason) => {
                self.cut += seconds;
                if self.cut > SILENT_CUT && loading.failure().is_none() {
                    let address = self.address.clone();
                    let kind = FailureKind::Unreachable { address };
                    loading.fail(failure(steps::CONNECT, kind, reason.clone(), false));
                }
                return;
            }
        }
        let (own, objects) = now.world;
        self.here += seconds;
        loading.start(steps::SCENE);
        if !(own || self.here > if objects { QUIET } else { EMPTY_WORLD }) {
            return;
        }
        loading.finish(steps::SCENE);
        let Files {
            total,
            done,
            failed,
        } = &now.files;
        loading.start(steps::MODELS);
        if *total > 0 && self.config.wait == Wait::All {
            // L'étape ne finit que dans le calme : une image dessinée en demande d'autres.
            let done = (*done as f64).min(*total as f64 - 0.5);
            loading.count(steps::MODELS, Unit::Items, done, Some(*total as f64));
        }
        let waiting = done < total && self.config.wait == Wait::All;
        self.quiet = if waiting { 0.0 } else { self.quiet + seconds };
        if self.quiet < QUIET || loading.failure().is_some() {
            return;
        }
        if !failed.is_empty()
            && !self.accepted
            && !self.automatic
            && self.config.missing == OnMissing::Ask
        {
            let files = failed.clone();
            let kind = FailureKind::Missing { files };
            loading.fail(failure(steps::MODELS, kind, String::new(), true));
            return;
        }
        loading.finish(steps::MODELS);
        if loading.all_done() {
            loading.complete();
        }
    }

    /// Une image. Rend la réponse du joueur que la page doit suivre (réessayer).
    pub fn frame(
        &mut self,
        cover: &mut Option<LoadingView>,
        now: &Now<'_>,
        seconds: f64,
    ) -> Option<Answer> {
        let input = std::mem::take(&mut self.input);
        if self.over {
            // L'écran s'efface.
            if let Some(view) = cover {
                let size = ui_size(now.size);
                let shown = view.frame(
                    &self.loading,
                    &self.tr,
                    &UiInput::default(),
                    (size, seconds as f32),
                    false,
                );
                if shown.is_err() || !view.visible() {
                    *cover = None;
                }
            }
            return None;
        }
        self.receive();
        if !self.loading.is_complete() {
            self.work(now, seconds);
        }
        self.loading.tick(seconds);
        if cover.is_none()
            && self.awaited == 0
            && self.loading.elapsed() >= NOT_WORTH
            && let Some(font) = &self.font
        {
            match LoadingView::remote(font.clone(), &self.config, &self.name, &self.tr)
                .and_then(|mut view| view.open(false).map(|()| view))
            {
                Ok(view) => *cover = Some(view),
                Err(e) => {
                    self.font = None;
                    self.messages.push(format!("écran de chargement : {e}"));
                }
            }
        }
        let ready = self.loading.is_complete();
        let press = ready && self.config.press_to_play && !self.automatic && cover.is_some();
        let answer = match cover.as_mut() {
            Some(view) => view
                .frame(
                    &self.loading,
                    &self.tr,
                    &input,
                    (ui_size(now.size), seconds as f32),
                    press,
                )
                .unwrap_or_else(|e| {
                    self.messages.push(format!("écran de chargement : {e}"));
                    None
                }),
            None => None,
        };
        let long = self.loading.elapsed() >= f64::from(self.config.min_seconds);
        if ready && (cover.is_none() || (long && (!press || answer == Some(Answer::Play)))) {
            self.end(cover);
            return None;
        }
        match answer {
            Some(Answer::Continue) => {
                self.accepted = true;
                self.loading.resume();
                None
            }
            Some(Answer::Retry) => {
                self.loading.resume();
                (self.cut, self.quiet) = (0.0, 0.0);
                Some(Answer::Retry)
            }
            _ => None,
        }
    }

    fn end(&mut self, cover: &mut Option<LoadingView>) {
        self.over = true;
        self.loading.close();
        self.timings
            .record(self.loading.key(), "", self.loading.timeline());
        if let (Some(storage), Ok(text)) = (
            crate::browser::settings(),
            serde_json::to_string(&self.timings),
        ) {
            let _ = storage.set_item(TIMINGS_KEY, &text);
        }
        if let Some(view) = cover {
            view.close();
        }
    }
}

fn ui_size(size: (u32, u32)) -> Vec2 {
    let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
    Vec2::new(DEFAULT_VIRTUAL_HEIGHT * aspect, DEFAULT_VIRTUAL_HEIGHT)
}

fn failure(step: &str, kind: FailureKind, detail: String, can_continue: bool) -> Failure {
    Failure {
        step: step.to_owned(),
        kind,
        detail,
        can_continue,
        can_menu: false,
    }
}
