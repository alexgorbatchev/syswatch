//! Android's side of the app.

use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use android_activity::AndroidApp;
use async_channel::{Receiver, Sender};
use gpui::Edges;
use gpui_mobile::android::host::{set_gpu_backend, GpuBackend};
use gpui_mobile::android::jni as platform;
use gpui_mobile_updater::Updater;

use super::update::{self, Ask};
use super::Device;

type Insets = (Sender<Edges<f32>>, Receiver<Edges<f32>>);

/// What lies over the edges of the window. The newest replaces one nobody has read yet.
fn insets() -> &'static Insets {
    static INSETS: OnceLock<Insets> = OnceLock::new();
    INSETS.get_or_init(|| async_channel::bounded(1))
}

/// Called by the activity, on its own thread.
#[no_mangle]
extern "C" fn Java_io_github_alexgorbatchev_syswatch_SyswatchActivity_nativeInsets(
    _: *mut c_void,
    _: *mut c_void,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) {
    let [top, right, bottom, left] = [top, right, bottom, left].map(|inset| inset as f32);
    let _ = insets().0.force_send(Edges {
        top,
        right,
        bottom,
        left,
    });
}

/// Called on a thread of its own once the library is loaded.
#[no_mangle]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("syswatch"),
    );
    platform::install_panic_hook();
    let Some(directory) = app.internal_data_path() else {
        log::error!("there is nowhere to keep anything");
        return;
    };
    let trying = Trying::begin(directory.join("drawing"));
    let _ = platform::init_platform(&app);
    let updater = updater(&app);
    let Some(shared) = platform::shared_platform() else {
        log::error!("there is no platform");
        return;
    };
    gpui::Application::with_platform(shared.into_rc())
        .with_assets(ely_core::Assets)
        .run(move |cx| {
            let device = Device {
                name: name(),
                insets: insets().1.clone(),
                raw_keys: true,
                leave: |_| leave(),
                updater,
            };
            match super::launch(&directory, device, cx) {
                Ok(()) => trying.worked(),
                Err(error) => log::error!("{error:#}"),
            }
        });
}

/// Has a newer version put in place of this one. It looks for one only when asked to.
fn updater(app: &AndroidApp) -> Option<update::Updater> {
    let (reports, states) = async_channel::unbounded();
    // SAFETY: both stay valid while the app runs.
    let updater = unsafe {
        Updater::start(app.vm_as_ptr(), app.activity_as_ptr(), move |state| {
            let _ = reports.try_send(state);
        })
    };
    let updater = match updater {
        Ok(updater) => updater,
        Err(error) => {
            log::error!("the app cannot be updated: {error}");
            return None;
        }
    };
    Some(update::Updater {
        installed: env!("CARGO_PKG_VERSION").into(),
        states,
        ask: Rc::new(move |ask| match ask {
            Ask::Check => updater.check(),
            Ask::Install => updater.install(),
            Ask::Cancel => updater.cancel(),
        }),
    })
}

/// As other apps do with the way back from their first screen.
fn leave() {
    let left = platform::with_env(|env| {
        let activity = platform::activity(env)?;
        let back = env.call_method(
            &activity,
            jni::jni_str!("moveTaskToBack"),
            jni::jni_sig!("(Z)Z"),
            &[jni::objects::JValue::Bool(true)],
        );
        back.map(|_| ()).map_err(|error| error.to_string())
    });
    if let Err(error) = left {
        log::error!("cannot leave: {error}");
    }
}

/// The model the phone is.
fn name() -> String {
    let mut text = [0u8; libc::PROP_VALUE_MAX as usize];
    // SAFETY: the buffer is as long as the longest value with its end.
    let length = unsafe {
        libc::__system_property_get(c"ro.product.model".as_ptr(), text.as_mut_ptr().cast())
    };
    let name = text.get(..usize::try_from(length).unwrap_or(0));
    match name.map(String::from_utf8_lossy) {
        Some(name) if !name.trim().is_empty() => name.trim().to_owned(),
        _ => "Phone".into(),
    }
}

/// Remembers that drawing was begun, as some drivers end the app with it.
struct Trying(PathBuf);

impl Trying {
    /// Draw in another way where the last time ended so.
    fn begin(path: PathBuf) -> Self {
        if path.exists() {
            log::warn!("the last start did not end well: drawing with OpenGL");
            set_gpu_backend(GpuBackend::Gl);
        }
        // Without it, the next start is as this one.
        let _ = fs::write(&path, b"");
        Self(path)
    }

    fn worked(self) {
        let _ = fs::remove_file(self.0);
    }
}
