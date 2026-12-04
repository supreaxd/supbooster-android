#![allow(non_snake_case)]

use std::sync::{Arc, Mutex};

use eframe::egui;

#[cfg(target_os = "android")]
mod service;

#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct ServiceController {
    app: winit::platform::android::activity::AndroidApp,
}

#[cfg(target_os = "android")]
impl ServiceController {
    fn new(app: winit::platform::android::activity::AndroidApp) -> Self {
        Self { app }
    }

    fn call(&self, method: &str) -> Result<(), String> {
        use jni::objects::{JClass, JObject};
        use jni::JavaVM;

        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr() as *mut jni::sys::JavaVM) }
            .map_err(|error| format!("JavaVM: {error}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNIEnv: {error}"))?;
        let activity =
            unsafe { JObject::from_raw(self.app.activity_as_ptr() as jni::sys::jobject) };

        // Resolve the app class through the activity's own class loader; a bare
        // FindClass from the NativeActivity thread is not guaranteed to see
        // application classes.
        let loader = env
            .call_method(
                &activity,
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .and_then(|value| value.l())
            .map_err(|error| format!("getClassLoader: {error}"))?;
        let class_name = env
            .new_string("com.supreaxd.supbooster.MainActivity")
            .map_err(|error| format!("class name: {error}"))?;
        let class = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[(&class_name).into()],
            )
            .and_then(|value| value.l())
            .map_err(|error| format!("loadClass: {error}"))?;
        let class = JClass::from(class);

        env.call_static_method(
            &class,
            method,
            "(Landroid/content/Context;)V",
            &[(&activity).into()],
        )
        .map(|_| ())
        .map_err(|error| format!("{method}: {error}"))
    }

    fn start(&self) -> Result<(), String> {
        self.call("startBooster")
    }

    fn stop(&self) -> Result<(), String> {
        self.call("stopBooster")
    }

    fn import_config(&self) -> Result<(), String> {
        self.call("importConfig")
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
pub struct ServiceController;

#[cfg(not(target_os = "android"))]
impl ServiceController {
    fn start(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }

    fn stop(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }

    fn import_config(&self) -> Result<(), String> {
        Err("Android only".to_string())
    }
}

type Controller = ServiceController;

struct AccountRow {
    username: String,
    status: String,
    hours_boosted: f64,
    total_items: Option<usize>,
    card_count: Option<usize>,
}

pub struct PocApp {
    text: String,
    status: Arc<Mutex<Vec<String>>>,
    controller: Option<Controller>,
}

impl PocApp {
    pub fn new(cc: &eframe::CreationContext<'_>, controller: Option<Controller>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Self {
            text: String::new(),
            status: Arc::new(Mutex::new(vec![
                "Hazır. Servis durumu her saniye yenilenir.".to_string(),
            ])),
            controller,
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
            ui.separator();

            ui.label(
                egui::RichText::new(format!("Durum: {}", service_status()))
                    .size(18.0)
                    .strong(),
            );

            let message = config_message();
            if !message.is_empty() {
                ui.label(
                    egui::RichText::new(message).color(egui::Color32::from_rgb(120, 200, 255)),
                );
            }

            ui.horizontal_wrapped(|ui| {
                let start = ui.add_enabled(
                    self.controller.is_some(),
                    egui::Button::new("Servisi başlat"),
                );
                if start.clicked() {
                    if let Some(controller) = &self.controller {
                        match controller.start() {
                            Ok(()) => self.push_status("Servis başlatıldı."),
                            Err(error) => self.push_status(format!("Başlatma hatası: {error}")),
                        }
                    }
                }

                let stop = ui.add_enabled(
                    self.controller.is_some(),
                    egui::Button::new("Servisi durdur"),
                );
                if stop.clicked() {
                    if let Some(controller) = &self.controller {
                        match controller.stop() {
                            Ok(()) => self.push_status("Servis durduruldu."),
                            Err(error) => self.push_status(format!("Durdurma hatası: {error}")),
                        }
                    }
                }

                let import = ui.add_enabled(
                    self.controller.is_some(),
                    egui::Button::new("Yapılandırma içe aktar"),
                );
                if import.clicked() {
                    if let Some(controller) = &self.controller {
                        match controller.import_config() {
                            Ok(()) => self.push_status("Dosya seçici açıldı."),
                            Err(error) => self.push_status(format!("İçe aktarma hatası: {error}")),
                        }
                    }
                }
            });

            ui.separator();
            ui.label("Hesaplar:");
            let accounts = account_views();
            if accounts.is_empty() {
                ui.label("Henüz hesap yüklenmedi.");
            } else {
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for account in accounts {
                            let inventory = match (account.total_items, account.card_count) {
                                (Some(total), Some(cards)) => {
                                    format!(" · {total} item ({cards} kart)")
                                }
                                _ => String::new(),
                            };
                            ui.label(format!(
                                "{} — {}{} · {:.1} sa",
                                account.username, account.status, inventory, account.hours_boosted
                            ));
                        }
                    });
            }

            ui.separator();
            egui::CollapsingHeader::new("Tanılama").show(ui, |ui| {
                ui.label("Yumuşak klavye testi:");
                ui.text_edit_singleline(&mut self.text);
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
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for line in self.status.lock().unwrap().iter() {
                            ui.label(line);
                        }
                    });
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

fn account_views() -> Vec<AccountRow> {
    #[cfg(target_os = "android")]
    {
        service::account_views()
            .into_iter()
            .map(|account| AccountRow {
                username: account.username,
                status: account.status,
                hours_boosted: account.hours_boosted,
                total_items: account.total_items,
                card_count: account.card_count,
            })
            .collect()
    }
    #[cfg(not(target_os = "android"))]
    {
        Vec::new()
    }
}

fn config_message() -> String {
    #[cfg(target_os = "android")]
    {
        service::config_message()
    }
    #[cfg(not(target_os = "android"))]
    {
        String::new()
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    service::init_logger();
    log::info!("SupBoost Android app starting");

    let controller = ServiceController::new(app.clone());
    let mut options = eframe::NativeOptions::default();
    options.event_loop_builder = Some(Box::new(move |builder| {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        builder.with_android_app(app);
    }));

    eframe::run_native(
        "SupBoost",
        options,
        Box::new(move |cc| Ok(Box::new(PocApp::new(cc, Some(controller))))),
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

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeReload(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    files_dir: jni::objects::JString,
) {
    let dir = env
        .get_string(&files_dir)
        .map(|value| value.into())
        .unwrap_or_default();
    service::reload(dir);
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_supreaxd_supbooster_BoosterService_nativeImportResult(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    success: jni::sys::jboolean,
    message: jni::objects::JString,
) {
    let message: String = env
        .get_string(&message)
        .map(|value| value.into())
        .unwrap_or_default();
    let prefix = if success == jni::sys::JNI_TRUE {
        "OK"
    } else {
        "HATA"
    };
    service::set_config_message(format!("{prefix}: {message}"));
}
