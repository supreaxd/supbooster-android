//! Android notification bridge.
//!
//! Keeps a JVM reference and a global reference to the `BoosterService` class so
//! worker threads can post real system notifications without the UI. Java does
//! the actual `NotificationManager` work in `Notifications.java`.

use jni::objects::{GlobalRef, JClass, JValue};
use jni::JavaVM;
use std::sync::OnceLock;

struct Bridge {
    vm: JavaVM,
    class: GlobalRef,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

/// Stores the JVM/class handle and installs the core notification sink.
///
/// Called from `nativeStart`, which Java invokes right after the service is
/// created, before the worker can emit drops or errors.
pub fn init(env: &mut jni::JNIEnv, class: &JClass) {
    if BRIDGE.get().is_some() {
        return;
    }
    let Ok(vm) = env.get_java_vm() else {
        log::warn!("notification bridge: could not read JavaVM");
        return;
    };
    let Ok(class_ref) = env.new_global_ref(class) else {
        log::warn!("notification bridge: could not pin service class");
        return;
    };
    let _ = BRIDGE.set(Bridge {
        vm,
        class: class_ref,
    });
    install_sink();
}

fn install_sink() {
    supbooster_core::notifications::set_sink(Some(Box::new(|kind, title, body| {
        post(kind.as_str(), title, body);
    })));
}

/// Current app language as a short code. The Java side uses it for the
/// notification channel name/description, so the channel follows the in-app
/// language instead of the device locale.
fn language_code() -> &'static str {
    match supbooster_core::data::get_global_settings().language {
        supbooster_core::i18n::Language::Turkish => "tr",
        supbooster_core::i18n::Language::Russian => "ru",
        supbooster_core::i18n::Language::English => "en",
    }
}

/// Posts a notification through `BoosterService.postEvent`.
pub fn post(kind: &str, title: &str, body: &str) {
    let Some(bridge) = BRIDGE.get() else {
        return;
    };
    let Ok(mut env) = bridge.vm.attach_current_thread_permanently() else {
        return;
    };
    let Ok(j_title) = env.new_string(title) else {
        return;
    };
    let Ok(j_body) = env.new_string(body) else {
        return;
    };
    let Ok(j_kind) = env.new_string(kind) else {
        return;
    };
    let Ok(j_lang) = env.new_string(language_code()) else {
        return;
    };
    let result = env.call_static_method(
        &bridge.class,
        "postEvent",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
        &[
            JValue::Object(&j_title),
            JValue::Object(&j_body),
            JValue::Object(&j_kind),
            JValue::Object(&j_lang),
        ],
    );
    if let Err(error) = result {
        log::warn!("notification bridge: postEvent failed: {error}");
    }
}
