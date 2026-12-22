//! Jeu SimpleEngine dans une application Android (phase 147) : `libsimpleengine.so`, chargée
//! par l'activité native de l'APK que fabrique `sebuild --platform android`. Aucun code Java.
//!
//! Vide sur les autres systèmes, pour que tout le workspace compile partout.
#![cfg(target_os = "android")]
// Le système cherche `android_main` par son nom : c'est la seule raison du `no_mangle`.
#![allow(unsafe_code)]

use winit::platform::android::activity::AndroidApp;

// SAFETY : `android_main` n'est définie qu'ici, avec la signature qu'attend android-activity.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let failed = match client::app::run_android(app) {
        Ok(()) => false,
        Err(err) => {
            // stderr va dans le journal du téléphone (`adb logcat -s RustStdoutStderr`).
            eprintln!("arrêt du jeu : {err:#}");
            std::thread::sleep(std::time::Duration::from_millis(200));
            true
        }
    };
    // Android garderait le processus ; une boucle d'événements ne s'y ouvre qu'une fois, et
    // le lancement suivant échouerait.
    std::process::exit(i32::from(failed));
}
