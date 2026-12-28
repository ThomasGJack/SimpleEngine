//! Jeu SimpleEngine dans une application Android (phase 147) : `libsimpleengine.so`, chargée
//! par l'activité native de l'APK que fabrique `sebuild --platform android`. Aucun code Java.
//!
//! Vide sur les autres systèmes, pour que tout le workspace compile partout.
#![cfg(target_os = "android")]
// Le système cherche `android_main` par son nom : c'est la seule raison du `no_mangle`.
#![allow(unsafe_code)]

mod gyro;
mod keyboard;
mod shaders;

use winit::platform::android::activity::AndroidApp;

// SAFETY : `android_main` n'est définie qu'ici, avec la signature qu'attend android-activity.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let window = app.clone();
    app.run_on_java_main_thread(Box::new(move || hide_system_bars(&window)));
    client::shader_cache::open_with(shaders::open);
    client::phone_keyboard::install(keyboard::open(app.clone()));
    let failed = match client::app::run_android(app.clone(), gyro::source(app.clone()), move || {
        is_destroyed(&app)
    }) {
        Ok(()) => false,
        Err(err) => {
            // stderr va dans le journal du téléphone (`adb logcat -s RustStdoutStderr`).
            eprintln!("arrêt du jeu : {err:#}");
            std::thread::sleep(std::time::Duration::from_millis(200));
            true
        }
    };
    // Android garderait le processus ; une boucle d'événements ne s'y ouvre qu'une fois, et
    // le lancement suivant échouerait. `exit` détruirait d'abord les verrous du pilote graphique,
    // dont ses fils se servent encore : Android y verrait un plantage. La partie est déjà
    // sauvegardée, le processus s'arrête donc tout de suite.
    // SAFETY : `_exit` (bionic) prend un entier, ne revient pas et n'a aucune condition.
    unsafe { _exit(i32::from(failed)) }
}

unsafe extern "C" {
    fn _exit(status: i32) -> !;
}

/// Android détruit l'activité (application balayée, réglage du téléphone changé) et attend que
/// `android_main` se termine : winit ne transmet pas cet événement, et sans réponse le système
/// déclare le jeu bloqué.
fn is_destroyed(app: &AndroidApp) -> bool {
    let activity: jni::sys::jobject = app.activity_as_ptr().cast();
    // SAFETY : android-activity garde la machine Java et une référence globale à l'activité
    // aussi longtemps que `app`.
    let answer = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }.attach_current_thread(
        |env| -> jni::errors::Result<bool> {
            let activity = unsafe { env.as_cast_raw::<jni::objects::JObject>(&activity)? };
            env.call_method(
                &*activity,
                jni::jni_str!("isDestroyed"),
                jni::jni_sig!("()Z"),
                &[],
            )?
            .z()
        },
    );
    answer.unwrap_or(false)
}

/// Cache l'heure et les boutons du système, qui prenaient une bande de l'écran. Un glissement
/// depuis le bord les remontre un instant. Appelé sur le fil Java principal, seul à toucher la
/// fenêtre.
fn hide_system_bars(app: &AndroidApp) {
    /// `WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE`.
    const SHOWN_BY_SWIPE: i32 = 2;
    /// Avant Android 11 : `SYSTEM_UI_FLAG_IMMERSIVE_STICKY`, `FULLSCREEN`, `HIDE_NAVIGATION` et
    /// les mises en page qui vont avec.
    const IMMERSIVE: i32 = 0x1706;
    let activity: jni::sys::jobject = app.activity_as_ptr().cast();
    // SAFETY : comme dans `is_destroyed`.
    let done = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }.attach_current_thread(
        |env| -> jni::errors::Result<()> {
            let activity = unsafe { env.as_cast_raw::<jni::objects::JObject>(&activity)? };
            let window = env
                .call_method(
                    &*activity,
                    jni::jni_str!("getWindow"),
                    jni::jni_sig!("()Landroid/view/Window;"),
                    &[],
                )?
                .l()?;
            if AndroidApp::sdk_version() < 30 {
                let view = env
                    .call_method(
                        &window,
                        jni::jni_str!("getDecorView"),
                        jni::jni_sig!("()Landroid/view/View;"),
                        &[],
                    )?
                    .l()?;
                env.call_method(
                    &view,
                    jni::jni_str!("setSystemUiVisibility"),
                    jni::jni_sig!("(I)V"),
                    &[IMMERSIVE.into()],
                )?;
                return Ok(());
            }
            let bars = env
                .call_static_method(
                    jni::jni_str!("android/view/WindowInsets$Type"),
                    jni::jni_str!("systemBars"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
                .i()?;
            let controller = env
                .call_method(
                    &window,
                    jni::jni_str!("getInsetsController"),
                    jni::jni_sig!("()Landroid/view/WindowInsetsController;"),
                    &[],
                )?
                .l()?;
            env.call_method(
                &controller,
                jni::jni_str!("setSystemBarsBehavior"),
                jni::jni_sig!("(I)V"),
                &[SHOWN_BY_SWIPE.into()],
            )?;
            env.call_method(
                &controller,
                jni::jni_str!("hide"),
                jni::jni_sig!("(I)V"),
                &[bars.into()],
            )?;
            Ok(())
        },
    );
    if let Err(err) = done {
        eprintln!("barres du système toujours affichées : {err}");
    }
}
