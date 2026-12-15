//! Platform-aware In-App Purchase bridge:
//! - Web & Desktop: Stripe Checkout (`BillingMode::WebStripe`)
//! - iOS: Native StoreKit 2 via `app/native/ios/KingsCoveStoreKit.swift` (`BillingMode::AppleIap`)
//! - Android: Native Google Play Billing via `mobile/android/.../BillingBridge.kt` (`BillingMode::GooglePlayIap`)

#[cfg(any(target_os = "ios", target_os = "android"))]
use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

#[cfg(any(target_os = "ios", target_os = "android"))]
use nsh_core::prelude::timer;
use serde::Deserialize;

/// Which payment rail this build uses to unlock hosting.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum BillingMode {
    WebStripe,
    AppleIap,
    GooglePlayIap,
}

impl BillingMode {
    pub const fn is_native_iap(self) -> bool {
        matches!(self, BillingMode::AppleIap | BillingMode::GooglePlayIap)
    }
}

/// Compile-time billing mode for this target platform.
pub const fn billing_mode() -> BillingMode {
    #[cfg(target_os = "ios")]
    {
        BillingMode::AppleIap
    }
    #[cfg(target_os = "android")]
    {
        BillingMode::GooglePlayIap
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        BillingMode::WebStripe
    }
}

/// Completed Apple StoreKit 2 purchase ready for server verification.
#[derive(Clone, Debug, Deserialize)]
pub struct ApplePurchaseResult {
    pub signed_transaction: String,
    pub product_id: String,
    pub transaction_id: u64,
}

/// Completed Google Play Billing purchase ready for server verification.
#[derive(Clone, Debug, Deserialize)]
pub struct GooglePurchaseResult {
    pub purchase_token: String,
    pub product_id: String,
    #[serde(default)]
    pub order_id: Option<String>,
}

#[cfg(any(target_os = "ios", target_os = "android"))]
static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);
#[cfg(any(target_os = "ios", target_os = "android"))]
static PENDING: OnceLock<Mutex<HashMap<u64, Result<String, String>>>> = OnceLock::new();

#[cfg(any(target_os = "ios", target_os = "android"))]
fn pending_map() -> &'static Mutex<HashMap<u64, Result<String, String>>> {
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn next_req_id() -> u64 {
    NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed)
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn complete_request(req_id: u64, ok: bool, payload: String) {
    if let Ok(mut map) = pending_map().lock() {
        map.insert(req_id, if ok { Ok(payload) } else { Err(payload) });
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
async fn await_request(req_id: u64, timeout: Duration) -> Result<String, String> {
    let steps = (timeout.as_millis() / 50).max(1) as u64;
    for _ in 0..steps {
        if let Ok(mut map) = pending_map().lock()
            && let Some(res) = map.remove(&req_id)
        {
            return res;
        }
        timer(Duration::from_millis(50)).await;
    }
    if let Ok(mut map) = pending_map().lock() {
        map.remove(&req_id);
    }
    Err("Store request timed out. Please try again.".to_owned())
}

// ----- iOS StoreKit 2 FFI -----

#[cfg(target_os = "ios")]
mod ios {
    use std::ffi::{CStr, CString, c_char};

    use super::*;

    type CompleteCb = extern "C" fn(u64, bool, *const c_char);

    unsafe extern "C" {
        fn kc_apple_iap_fetch_price(req_id: u64, product_id: *const c_char, cb: CompleteCb);
        fn kc_apple_iap_purchase(req_id: u64, product_id: *const c_char, cb: CompleteCb);
        fn kc_apple_iap_restore(req_id: u64, product_id: *const c_char, cb: CompleteCb);
        fn kc_apple_iap_finish(transaction_id: u64);
    }

    extern "C" fn on_complete(req_id: u64, ok: bool, payload: *const c_char) {
        let text = if payload.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(payload) }.to_string_lossy().into_owned()
        };
        complete_request(req_id, ok, text);
    }

    pub async fn fetch_price(product_id: &str) -> Option<String> {
        let c_id = CString::new(product_id).ok()?;
        let req_id = next_req_id();
        unsafe { kc_apple_iap_fetch_price(req_id, c_id.as_ptr(), on_complete) };
        await_request(req_id, Duration::from_secs(10)).await.ok()
    }

    pub async fn purchase(product_id: &str) -> Result<ApplePurchaseResult, String> {
        let c_id = CString::new(product_id).map_err(|_| "Invalid product id".to_owned())?;
        let req_id = next_req_id();
        unsafe { kc_apple_iap_purchase(req_id, c_id.as_ptr(), on_complete) };
        let json = await_request(req_id, Duration::from_secs(180)).await?;
        serde_json::from_str(&json).map_err(|e| format!("Invalid App Store purchase response: {e}"))
    }

    pub async fn restore(product_id: &str) -> Result<Vec<String>, String> {
        let c_id = CString::new(product_id).map_err(|_| "Invalid product id".to_owned())?;
        let req_id = next_req_id();
        unsafe { kc_apple_iap_restore(req_id, c_id.as_ptr(), on_complete) };
        let json = await_request(req_id, Duration::from_secs(60)).await?;
        serde_json::from_str(&json).map_err(|e| format!("Invalid App Store restore response: {e}"))
    }

    pub fn finish(transaction_id: u64) {
        unsafe { kc_apple_iap_finish(transaction_id) };
    }
}

// ----- Android Google Play Billing JNI Bridge -----

#[cfg(target_os = "android")]
mod android {
    use std::sync::OnceLock;

    use jni::{
        JNIEnv, JavaVM,
        objects::{GlobalRef, JClass, JString, JValue},
        sys::{jboolean, jlong},
    };

    use super::*;

    struct AndroidBridge {
        vm: JavaVM,
        class: GlobalRef,
    }

    static BRIDGE: OnceLock<AndroidBridge> = OnceLock::new();

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_kingscove_app_BillingBridge_nativeInit(
        env: JNIEnv<'_>,
        class: JClass<'_>,
    ) {
        if let (Ok(vm), Ok(global)) = (env.get_java_vm(), env.new_global_ref(class)) {
            let _ = BRIDGE.set(AndroidBridge { vm, class: global });
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_kingscove_app_BillingBridge_nativeOnResult(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        req_id: jlong,
        ok: jboolean,
        payload: JString<'_>,
    ) {
        let text = env
            .get_string(&payload)
            .map(|s| String::from(s))
            .unwrap_or_else(|_| "Billing callback decode failed".to_owned());
        complete_request(req_id as u64, ok != 0, text);
    }

    fn invoke(method: &str, req_id: u64, product_id: &str) -> Result<(), String> {
        let Some(bridge) = BRIDGE.get() else {
            return Err("Google Play Billing is only available in the packaged Android app.".to_owned());
        };
        let mut env = bridge.vm.attach_current_thread().map_err(|e| format!("JNI attach failed: {e}"))?;
        let j_prod = env.new_string(product_id).map_err(|e| format!("JNI string failed: {e}"))?;
        let cls: &JClass<'_> = bridge.class.as_obj().into();
        env.call_static_method(
            cls,
            method,
            "(JLjava/lang/String;)V",
            &[JValue::Long(req_id as jlong), JValue::Object(&j_prod)],
        )
        .map_err(|e| format!("Google Play Billing call `{method}` failed: {e}"))?;
        Ok(())
    }

    pub async fn fetch_price(product_id: &str) -> Option<String> {
        let req_id = next_req_id();
        invoke("fetchPrice", req_id, product_id).ok()?;
        await_request(req_id, Duration::from_secs(10)).await.ok()
    }

    pub async fn purchase(product_id: &str) -> Result<GooglePurchaseResult, String> {
        let req_id = next_req_id();
        invoke("purchase", req_id, product_id)?;
        let json = await_request(req_id, Duration::from_secs(180)).await?;
        serde_json::from_str(&json).map_err(|e| format!("Invalid Google Play purchase response: {e}"))
    }

    pub async fn restore(product_id: &str) -> Result<Vec<GooglePurchaseResult>, String> {
        let req_id = next_req_id();
        invoke("restore", req_id, product_id)?;
        let json = await_request(req_id, Duration::from_secs(60)).await?;
        serde_json::from_str(&json).map_err(|e| format!("Invalid Google Play restore response: {e}"))
    }
}

// ----- Public Cross-Platform Entry Points -----

/// Fetches the localized store display price (e.g. `"$4.99"` / `"€5,49"`) on
/// iOS/Android, or returns `None` on Web/Desktop (which uses the server's price).
pub async fn fetch_display_price(product_id: &str) -> Option<String> {
    #[cfg(target_os = "ios")]
    {
        ios::fetch_price(product_id).await
    }
    #[cfg(target_os = "android")]
    {
        android::fetch_price(product_id).await
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = product_id;
        None
    }
}

pub async fn purchase_apple(product_id: &str) -> Result<ApplePurchaseResult, String> {
    #[cfg(target_os = "ios")]
    {
        ios::purchase(product_id).await
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = product_id;
        Err("Apple In-App Purchase is only available on iOS.".to_owned())
    }
}

pub fn finish_apple_transaction(transaction_id: u64) {
    #[cfg(target_os = "ios")]
    {
        ios::finish(transaction_id);
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = transaction_id;
    }
}

pub async fn restore_apple(product_id: &str) -> Result<Vec<String>, String> {
    #[cfg(target_os = "ios")]
    {
        ios::restore(product_id).await
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = product_id;
        Err("Apple Restore Purchases is only available on iOS.".to_owned())
    }
}

pub async fn purchase_google(product_id: &str) -> Result<GooglePurchaseResult, String> {
    #[cfg(target_os = "android")]
    {
        android::purchase(product_id).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = product_id;
        Err("Google Play Billing is only available on Android.".to_owned())
    }
}

pub async fn restore_google(product_id: &str) -> Result<Vec<GooglePurchaseResult>, String> {
    #[cfg(target_os = "android")]
    {
        android::restore(product_id).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = product_id;
        Err("Google Play Restore Purchases is only available on Android.".to_owned())
    }
}
