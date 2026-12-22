//! Gyroscope du téléphone (phase 132), par l'interface C d'Android. winit ne le donne pas.
//!
//! Les mesures arrivent 200 fois par seconde dans un fil à part, qui additionne les rotations ;
//! le jeu prend la somme à chaque image. Le capteur reste éteint tant que personne ne vise avec.

use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Thread;
use std::time::{Duration, Instant};

use client::game_io::MotionSource;
use ndk_sys::{
    ALooper, ALooper_pollOnce, ALooper_prepare, ASENSOR_TYPE_ACCELEROMETER, ASENSOR_TYPE_GRAVITY,
    ASENSOR_TYPE_GYROSCOPE, ASensor, ASensorEvent, ASensorEventQueue,
    ASensorEventQueue_disableSensor, ASensorEventQueue_enableSensor, ASensorEventQueue_getEvents,
    ASensorEventQueue_setEventRate, ASensorManager, ASensorManager_createEventQueue,
    ASensorManager_getDefaultSensor, ASensorManager_getInstance,
};
use se_input::{Motion, to_screen};
use winit::platform::android::activity::AndroidApp;

/// Écart entre deux mesures (µs) : 200 par seconde, le plus qu'Android donne sans permission.
const EVERY: i32 = 5_000;
/// Un trou plus long entre deux mesures (s) n'est pas un mouvement continu.
const GAP: f32 = 0.1;
/// Écart entre deux lectures du sens de l'écran.
const DISPLAY_EVERY: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Shared {
    /// Un réglage du jeu se sert du gyroscope.
    wanted: AtomicBool,
    /// Le téléphone en a un.
    present: AtomicBool,
    /// Rotation depuis la dernière lecture et direction du haut, dans le repère du téléphone.
    motion: Mutex<Motion>,
}

/// Lit le gyroscope de ce téléphone. Sans gyroscope, ou si le fil ne démarre pas, la lecture
/// répond toujours `None`.
pub fn source(app: AndroidApp) -> MotionSource {
    let shared = Arc::new(Shared::default());
    let worker = {
        let shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("se-gyroscope".to_owned())
            .spawn(move || listen(&shared))
            .map(|t| t.thread().clone())
            .ok()
    };
    let mut turns = 0;
    let mut checked: Option<Instant> = None;
    Box::new(move |wanted| {
        if shared.wanted.swap(wanted, Ordering::Relaxed) != wanted {
            worker.as_ref().map(Thread::unpark);
        }
        if !shared.present.load(Ordering::Relaxed) {
            return None;
        }
        if !wanted {
            return Some(Motion::default());
        }
        // Le joueur peut retourner son téléphone couché : l'écran suit, la visée aussi.
        if checked.is_none_or(|t| t.elapsed() > DISPLAY_EVERY) {
            turns = display_turns(&app).unwrap_or(turns);
            checked = Some(Instant::now());
        }
        let mut motion = shared.motion.lock().unwrap_or_else(PoisonError::into_inner);
        let turned = std::mem::take(&mut motion.turned);
        Some(Motion {
            turned: to_screen(turned, turns),
            up: to_screen(motion.up, turns),
        })
    })
}

/// Rotation de l'affichage, en quarts de tour (`Display.getRotation`).
fn display_turns(app: &AndroidApp) -> Option<u8> {
    let activity: jni::sys::jobject = app.activity_as_ptr().cast();
    // SAFETY : android-activity garde la machine Java et une référence globale à l'activité
    // aussi longtemps que `app`.
    unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }
        .attach_current_thread(|env| -> jni::errors::Result<i32> {
            let activity = unsafe { env.as_cast_raw::<jni::objects::JObject>(&activity)? };
            let windows = env
                .call_method(
                    &*activity,
                    jni::jni_str!("getWindowManager"),
                    jni::jni_sig!("()Landroid/view/WindowManager;"),
                    &[],
                )?
                .l()?;
            let display = env
                .call_method(
                    &windows,
                    jni::jni_str!("getDefaultDisplay"),
                    jni::jni_sig!("()Landroid/view/Display;"),
                    &[],
                )?
                .l()?;
            env.call_method(
                &display,
                jni::jni_str!("getRotation"),
                jni::jni_sig!("()I"),
                &[],
            )?
            .i()
        })
        .ok()
        .and_then(|turns| u8::try_from(turns).ok())
}

/// File de mesures d'un fil et capteurs qui l'alimentent.
struct Sensors {
    queue: *mut ASensorEventQueue,
    gyroscope: *const ASensor,
    /// Pesanteur, sinon accéléromètre ; nul si le téléphone n'a ni l'un ni l'autre.
    gravity: *const ASensor,
}

impl Sensors {
    /// `None` : pas de gyroscope.
    fn open() -> Option<Self> {
        // SAFETY : fonctions du NDK appelées depuis un fil qui vient de préparer sa boucle ;
        // chaque pointeur est vérifié avant usage. Le gestionnaire et les capteurs vivent
        // autant que le processus.
        unsafe {
            let looper: *mut ALooper = ALooper_prepare(0);
            let manager: *mut ASensorManager = ASensorManager_getInstance();
            if looper.is_null() || manager.is_null() {
                return None;
            }
            let sensor = |kind| ASensorManager_getDefaultSensor(manager, kind);
            let gyroscope = sensor(ASENSOR_TYPE_GYROSCOPE);
            if gyroscope.is_null() {
                return None;
            }
            let mut gravity = sensor(ASENSOR_TYPE_GRAVITY);
            if gravity.is_null() {
                gravity = sensor(ASENSOR_TYPE_ACCELEROMETER);
            }
            let queue = ASensorManager_createEventQueue(manager, looper, 1, None, ptr::null_mut());
            (!queue.is_null()).then_some(Self {
                queue,
                gyroscope,
                gravity,
            })
        }
    }

    fn power(&self, on: bool) {
        for sensor in [self.gyroscope, self.gravity] {
            if sensor.is_null() {
                continue;
            }
            // SAFETY : file et capteur valides (voir `open`), utilisés par ce seul fil.
            unsafe {
                if on {
                    ASensorEventQueue_enableSensor(self.queue, sensor);
                    ASensorEventQueue_setEventRate(self.queue, sensor, EVERY);
                } else {
                    ASensorEventQueue_disableSensor(self.queue, sensor);
                }
            }
        }
    }

    /// Attend une mesure (200 ms au plus), puis passe chacune à `each` : genre, instant (ns),
    /// valeurs.
    fn read(&self, mut each: impl FnMut(i32, i64, [f32; 3])) {
        // SAFETY : la boucle est celle de ce fil ; les sorties facultatives sont nulles.
        unsafe { ALooper_pollOnce(200, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };
        loop {
            // SAFETY : `ASensorEvent` est une structure C de nombres : tout à zéro est valide.
            let mut event: ASensorEvent = unsafe { std::mem::zeroed() };
            // SAFETY : la file est valide et `event` peut recevoir une mesure.
            if unsafe { ASensorEventQueue_getEvents(self.queue, &raw mut event, 1) } <= 0 {
                return;
            }
            // SAFETY : les trois capteurs demandés remplissent `data` avec x, y et z.
            let data = unsafe { event.__bindgen_anon_1.__bindgen_anon_1.data };
            each(event.type_, event.timestamp, [data[0], data[1], data[2]]);
        }
    }
}

fn listen(shared: &Shared) {
    let Some(sensors) = Sensors::open() else {
        return;
    };
    shared.present.store(true, Ordering::Relaxed);
    loop {
        if !shared.wanted.load(Ordering::Relaxed) {
            std::thread::park();
            continue;
        }
        sensors.power(true);
        let mut last: Option<i64> = None;
        while shared.wanted.load(Ordering::Relaxed) {
            sensors.read(|kind, time, values| {
                let mut motion = shared.motion.lock().unwrap_or_else(PoisonError::into_inner);
                if kind != ASENSOR_TYPE_GYROSCOPE {
                    motion.up = values;
                    return;
                }
                let dt = last.map_or(0.0, |t| (time - t) as f32 * 1e-9);
                last = Some(time);
                if (0.0..GAP).contains(&dt) {
                    for (sum, rate) in motion.turned.iter_mut().zip(values) {
                        *sum += rate * dt;
                    }
                }
            });
        }
        sensors.power(false);
        *shared.motion.lock().unwrap_or_else(PoisonError::into_inner) = Motion::default();
    }
}
