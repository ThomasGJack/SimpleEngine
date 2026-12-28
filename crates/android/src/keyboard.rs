//! Clavier du téléphone : un champ de texte d'Android, invisible, reçoit ce que tape le joueur.
//!
//! Sans champ à lui, une activité native ne reçoit que des touches : ni accents, ni mots proposés,
//! et le clavier d'un téléphone couché s'ouvre dans une page à lui, qui cache le jeu. Ce champ
//! (`android.widget.EditText`, créé par JNI : l'APK reste sans code Java) demande un clavier
//! réduit. Seul le fil principal de Java a le droit d'y toucher.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use client::phone_keyboard::{PhoneKeyboard, Reading};
use jni::objects::{JObject, JString};
use jni::refs::Global;
use jni::{Env, jni_sig, jni_str};
use winit::platform::android::activity::AndroidApp;

/// `InputType.TYPE_CLASS_TEXT`, avec majuscule en début de phrase (`CAP_SENTENCES`) et
/// correction (`AUTO_CORRECT`).
const SENTENCE: i32 = 0x1 | 0x4000 | 0x8000;
/// `TYPE_CLASS_TEXT` sans proposition de mots (`NO_SUGGESTIONS`) : un code ou un nom.
const WORD: i32 = 0x1 | 0x8_0000;
/// `EditorInfo` : ni plein écran (`IME_FLAG_NO_FULLSCREEN`), ni page de saisie
/// (`IME_FLAG_NO_EXTRACT_UI`). `IME_ACTION_GO` : la touche du bas envoie « Entrée » au jeu.
const REDUCED: i32 = 0x0200_0000 | 0x1000_0000 | 0x2;
/// `View.VISIBLE` et `View.GONE`.
const VISIBLE: i32 = 0;
const GONE: i32 = 8;
/// `View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS` : pas de mot de passe proposé.
const NO_AUTOFILL: i32 = 8;
/// Le clavier est redemandé jusque-là : Android l'ignore tant que le champ n'est pas en place.
const PATIENCE: Duration = Duration::from_secs(10);

/// Ce que le jeu demande au prochain passage sur le fil de Java.
#[derive(Default)]
struct Orders {
    /// Ouvrir (type de saisie) ou fermer (`None`).
    show: Option<Option<i32>>,
    write: Option<(String, usize)>,
}

#[derive(Default)]
struct Shared {
    field: Option<Arc<Global<JObject<'static>>>>,
    orders: Orders,
    /// Un passage est déjà en route.
    waiting: bool,
    /// Le clavier est demandé depuis cet instant, et pas encore ouvert.
    asked: Option<Instant>,
    /// Le clavier s'est ouvert depuis la demande.
    seen: bool,
    reading: Reading,
}

struct Keyboard {
    app: AndroidApp,
    shared: Arc<Mutex<Shared>>,
}

/// Clavier de l'activité `app`.
pub(crate) fn open(app: AndroidApp) -> Box<dyn PhoneKeyboard> {
    Box::new(Keyboard {
        app,
        shared: Arc::default(),
    })
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keyboard {
    /// Un passage sur le fil de Java, s'il n'y en a pas déjà un en route.
    fn wake(&self) {
        if std::mem::replace(&mut lock(&self.shared).waiting, true) {
            return;
        }
        let (app, shared) = (self.app.clone(), self.shared.clone());
        self.app
            .run_on_java_main_thread(Box::new(move || pass(&app, &shared)));
    }
}

impl PhoneKeyboard for Keyboard {
    fn open(&mut self, sentence: bool) {
        let kind = if sentence { SENTENCE } else { WORD };
        let mut shared = lock(&self.shared);
        shared.orders.show = Some(Some(kind));
        shared.reading.dismissed = false;
    }

    fn write(&mut self, text: &str, caret: usize) {
        let mut shared = lock(&self.shared);
        shared.orders.write = Some((text.to_owned(), caret));
        shared.reading.typed = None;
    }

    fn read(&mut self) -> Reading {
        self.wake();
        lock(&self.shared).reading.clone()
    }

    fn close(&mut self) {
        let mut shared = lock(&self.shared);
        shared.orders = Orders {
            show: Some(None),
            write: None,
        };
        shared.reading = Reading::default();
        drop(shared);
        self.wake();
    }
}

/// Sur le fil principal de Java : obéit, puis relit le champ et la place du clavier.
fn pass(app: &AndroidApp, shared: &Mutex<Shared>) {
    let mut state = lock(shared);
    state.waiting = false;
    let orders = std::mem::take(&mut state.orders);
    let field = state.field.clone();
    drop(state);
    let activity: jni::sys::jobject = app.activity_as_ptr().cast();
    // SAFETY : android-activity garde la machine Java et une référence globale à l'activité
    // aussi longtemps que `app`.
    let done = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }.attach_current_thread(
        |env| -> jni::errors::Result<()> {
            let activity = unsafe { env.as_cast_raw::<JObject>(&activity)? };
            let field = match field {
                Some(field) => field,
                None => {
                    let field = Arc::new(new_field(env, &activity)?);
                    lock(shared).field = Some(field.clone());
                    field
                }
            };
            obey(env, &activity, &field, orders, shared)?;
            look(env, &activity, &field, shared)
        },
    );
    if let Err(err) = done {
        eprintln!("clavier du téléphone : {err}");
    }
}

/// Champ d'un pixel, ajouté à l'activité.
fn new_field(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
) -> jni::errors::Result<Global<JObject<'static>>> {
    let field = env.new_object(
        jni_str!("android/widget/EditText"),
        jni_sig!("(Landroid/content/Context;)V"),
        &[activity.into()],
    )?;
    for (name, value) in [
        (jni_str!("setImeOptions"), REDUCED),
        (jni_str!("setImportantForAutofill"), NO_AUTOFILL),
        (jni_str!("setVisibility"), GONE),
    ] {
        env.call_method(&field, name, jni_sig!("(I)V"), &[value.into()])?;
    }
    let size = env.new_object(
        jni_str!("android/view/ViewGroup$LayoutParams"),
        jni_sig!("(II)V"),
        &[1.into(), 1.into()],
    )?;
    env.call_method(
        activity,
        jni_str!("addContentView"),
        jni_sig!("(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V"),
        &[(&field).into(), (&size).into()],
    )?;
    env.new_global_ref(&field)
}

fn obey(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
    field: &JObject<'_>,
    orders: Orders,
    shared: &Mutex<Shared>,
) -> jni::errors::Result<()> {
    match orders.show {
        Some(Some(kind)) => {
            for (name, value) in [
                (jni_str!("setInputType"), kind),
                (jni_str!("setVisibility"), VISIBLE),
            ] {
                env.call_method(field, name, jni_sig!("(I)V"), &[value.into()])?;
            }
            env.call_method(field, jni_str!("requestFocus"), jni_sig!("()Z"), &[])?;
            let mut state = lock(shared);
            state.asked = Some(Instant::now());
            state.seen = false;
            state.reading.dismissed = false;
        }
        Some(None) => {
            let token = env
                .call_method(
                    field,
                    jni_str!("getWindowToken"),
                    jni_sig!("()Landroid/os/IBinder;"),
                    &[],
                )?
                .l()?;
            let manager = input_manager(env, activity)?;
            env.call_method(
                &manager,
                jni_str!("hideSoftInputFromWindow"),
                jni_sig!("(Landroid/os/IBinder;I)Z"),
                &[(&token).into(), 0.into()],
            )?;
            env.call_method(field, jni_str!("clearFocus"), jni_sig!("()V"), &[])?;
            env.call_method(
                field,
                jni_str!("setVisibility"),
                jni_sig!("(I)V"),
                &[GONE.into()],
            )?;
            lock(shared).asked = None;
        }
        None => {}
    }
    if let Some((text, caret)) = orders.write {
        let place = text.get(..caret).unwrap_or(&text).encode_utf16().count();
        let text = env.new_string(&text)?;
        env.call_method(
            field,
            jni_str!("setText"),
            jni_sig!("(Ljava/lang/CharSequence;)V"),
            &[(&text).into()],
        )?;
        env.call_method(
            field,
            jni_str!("setSelection"),
            jni_sig!("(I)V"),
            &[i32::try_from(place).unwrap_or(0).into()],
        )?;
    }
    Ok(())
}

fn look(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
    field: &JObject<'_>,
    shared: &Mutex<Shared>,
) -> jni::errors::Result<()> {
    let text = env
        .call_method(
            field,
            jni_str!("getText"),
            jni_sig!("()Landroid/text/Editable;"),
            &[],
        )?
        .l()?;
    let text = env
        .call_method(
            &text,
            jni_str!("toString"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let text = env.cast_local::<JString>(text)?.try_to_string(env)?;
    let place = env
        .call_method(field, jni_str!("getSelectionEnd"), jni_sig!("()I"), &[])?
        .i()?;
    let caret = bytes(&text, usize::try_from(place).unwrap_or(0));
    let covered = covered(env, activity)?;

    let mut state = lock(shared);
    // Le jeu a fermé le clavier, ou réécrit la ligne, pendant cette lecture : elle ne vaut plus.
    if matches!(state.orders.show, Some(None)) {
        return Ok(());
    }
    if state.orders.write.is_none() {
        state.reading.typed = Some((text, caret));
    }
    state.reading.covered = covered;
    if covered > 0.0 {
        state.seen = true;
        if let Some(since) = state.asked.take() {
            println!(
                "clavier du téléphone : ouvert en {:.1} s, sur {:.0} % de l'écran",
                since.elapsed().as_secs_f32(),
                covered * 100.0
            );
        }
    }
    state.reading.dismissed = state.seen && covered == 0.0;
    let insist = state.asked.is_some();
    if state.asked.is_some_and(|since| since.elapsed() >= PATIENCE) {
        // Un clavier branché, ou un téléphone qui n'en a pas : le jeu reçoit quand même les touches.
        println!("clavier du téléphone : Android ne l'ouvre pas");
        state.asked = None;
    }
    drop(state);
    if insist {
        let manager = input_manager(env, activity)?;
        env.call_method(
            &manager,
            jni_str!("showSoftInput"),
            jni_sig!("(Landroid/view/View;I)Z"),
            &[field.into(), 0.into()],
        )?;
    }
    Ok(())
}

/// Place en octets d'une place en unités UTF-16, celles de Java.
fn bytes(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (at, letter) in text.char_indices() {
        if seen >= units {
            return at;
        }
        seen += letter.len_utf16();
    }
    text.len()
}

fn input_manager<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'_>,
) -> jni::errors::Result<JObject<'local>> {
    let name = env.new_string("input_method")?;
    env.call_method(
        activity,
        jni_str!("getSystemService"),
        jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
        &[(&name).into()],
    )?
    .l()
}

/// Part de la fenêtre que couvre le clavier, depuis le bas.
fn covered(env: &mut Env<'_>, activity: &JObject<'_>) -> jni::errors::Result<f32> {
    /// Avant Android 11, l'écart avec la zone visible compte aussi les barres du système.
    const LEAST: f32 = 0.15;
    let window = env
        .call_method(
            activity,
            jni_str!("getWindow"),
            jni_sig!("()Landroid/view/Window;"),
            &[],
        )?
        .l()?;
    let view = env
        .call_method(
            &window,
            jni_str!("getDecorView"),
            jni_sig!("()Landroid/view/View;"),
            &[],
        )?
        .l()?;
    let height = env
        .call_method(&view, jni_str!("getHeight"), jni_sig!("()I"), &[])?
        .i()?
        .max(1);
    if AndroidApp::sdk_version() < 30 {
        let area = env.new_object(jni_str!("android/graphics/Rect"), jni_sig!("()V"), &[])?;
        env.call_method(
            &view,
            jni_str!("getWindowVisibleDisplayFrame"),
            jni_sig!("(Landroid/graphics/Rect;)V"),
            &[(&area).into()],
        )?;
        let bottom = env
            .get_field(&area, jni_str!("bottom"), jni_sig!("I"))?
            .i()?;
        let part = (height - bottom) as f32 / height as f32;
        return Ok(if part > LEAST { part } else { 0.0 });
    }
    let insets = env
        .call_method(
            &view,
            jni_str!("getRootWindowInsets"),
            jni_sig!("()Landroid/view/WindowInsets;"),
            &[],
        )?
        .l()?;
    if insets.is_null() {
        return Ok(0.0);
    }
    let kind = env
        .call_static_method(
            jni_str!("android/view/WindowInsets$Type"),
            jni_str!("ime"),
            jni_sig!("()I"),
            &[],
        )?
        .i()?;
    let insets = env
        .call_method(
            &insets,
            jni_str!("getInsets"),
            jni_sig!("(I)Landroid/graphics/Insets;"),
            &[kind.into()],
        )?
        .l()?;
    let bottom = env
        .get_field(&insets, jni_str!("bottom"), jni_sig!("I"))?
        .i()?;
    Ok(bottom as f32 / height as f32)
}
