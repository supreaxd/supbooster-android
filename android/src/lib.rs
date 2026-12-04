#![allow(non_snake_case)]

use std::sync::{Arc, Mutex};

use eframe::egui;

#[cfg(target_os = "android")]
mod service;

pub struct PocApp {
    text: String,
    status: Arc<Mutex<Vec<String>>>,
}

impl PocApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Self {
            text: String::new(),
            status: Arc::new(Mutex::new(vec![
                "Hazır. Klavyeyi ve Steam bağlantısını test edebilirsin.".to_string(),
            ])),
        }
    }

    fn push_status(&self, line: impl Into<String>) {
        self.status.lock().unwrap().push(line.into());
    }

    fn run_probe<F>(&self, ctx: &egui::Context, label: &'static str, probe: F)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        self.push_status(format!("{label}: çalışıyor..."));
        let status = Arc::clone(&self.status);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = probe();
            let line = match result {
                Ok(value) => format!("{label}: OK — {value}"),
                Err(error) => format!("{label}: HATA — {error}"),
            };
            status.lock().unwrap().push(line);
            ctx.request_repaint();
        });
    }
}

impl eframe::App for PocApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Keep the service status fresh while the app is in the foreground.
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        egui::CentralPanel::default().show(ctx, |ui| {
            // Leave room for the Android status bar; winit does not expose
            // safe-area insets yet.
            ui.add_space(32.0);
            ui.heading("SupBoost");
            ui.label("Samsung SM-A245F · Android 14 · arm64-v8a");
            ui.label(format!("Arka plan servisi: {}", service_status()));
            ui.separator();

            ui.label("Yumuşak klavye testi:");
            ui.text_edit_singleline(&mut self.text);
            ui.label(if self.text.is_empty() {
                "(bir şey yaz)"
            } else {
                self.text.as_str()
            });
            ui.separator();

            ui.horizontal_wrapped(|ui| {
                if ui.button("Steam CM bağlantısı").clicked() {
                    self.run_probe(ctx, "CM", supbooster_core::steam_cm_probe);
                }
                if ui.button("Steam HTTPS testi").clicked() {
                    self.run_probe(ctx, "HTTPS", supbooster_core::https_probe);
                }
                if ui.button("Temizle").clicked() {
                    self.status.lock().unwrap().clear();
                }
            });

            ui.separator();
            ui.label("Sonuçlar:");
            egui::ScrollArea::vertical().show(ui, |ui| {
                for line in self.status.lock().unwrap().iter() {
                    ui.label(line);
                }
            });
        });
    }
}

fn service_status() -> String {
    #[cfg(target_os = "android")]
    {
        service::status()
    }
    #[cfg(not(target_os = "android"))]
    {
        "masaüstü önizleme".to_string()
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    service::init_logger();
    log::info!("SupBoost Android POC starting");

    let mut options = eframe::NativeOptions::default();
    options.event_loop_builder = Some(Box::new(move |builder| {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        builder.with_android_app(app);
    }));

    eframe::run_native(
        "SupBoost POC",
        options,
        Box::new(|cc| Ok(Box::new(PocApp::new(cc)))),
    )
    .unwrap();
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeStart(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    files_dir: jni::objects::JString,
) {
    let dir = env
        .get_string(&files_dir)
        .map(|value| value.into())
        .unwrap_or_default();
    service::start(dir);
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeStop(
    _env: jni::JNIEnv,
    _class: jni::objects::JClass,
) {
    service::stop();
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeStatus(
    env: jni::JNIEnv,
    _class: jni::objects::JClass,
) -> jni::sys::jstring {
    env.new_string(service::status())
        .map(|value| value.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
