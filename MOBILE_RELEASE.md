# King's Cove Mobile Release Guide (iOS & Android)

King's Cove uses **Option A (Native In-App Purchases on iOS & Android + Stripe Checkout on Web)** backed by a single email-based account entitlement in SQLite (`entitlements` table).

## Cross-Platform Access (Web ↔ iOS ↔ Android)

Every purchase — whether via **Stripe** on Web, **StoreKit 2** on iOS, or **Google Play Billing** on Android — writes to the same `entitlements` table keyed by `user_id` (the player's verified email):

- **Bought on Web (Stripe) → Downloads iOS/Android app:** Tap **Already purchased? Sign in** (or Profile), verify your email with the 6-digit code, and hosting unlocks immediately.
- **Bought on iOS or Android (IAP) → Opens Web or other mobile OS:** Sign in with the same email and hosting unlocks immediately.
- **Reinstalling / new phone on the same store:** Sign in and tap **Restore Purchases** on iOS or Android.

## Store Product Configuration

Create one **non-consumable** in-app purchase in both stores with the exact Product ID:

- **Bundle ID / Application ID:** `dev.kingscove.app` (configured in `app/nsh.json` and `mobile/android/app/build.gradle.kts`)
- **Product ID:** `dev.kingscove.app.host_unlock` (`KC_IAP_PRODUCT_ID`)
- **Type:** Non-Consumable (one-time purchase, e.g. $4.99 / Tier 5)

## Server Environment Variables (Fly.io)

Non-secret defaults are already set in `fly.toml`:

- `KC_IAP_PRODUCT_ID=dev.kingscove.app.host_unlock`
- `KC_APPLE_BUNDLE_ID=dev.kingscove.app` (enables cryptographic StoreKit 2 JWS verification anchored to `Apple Root CA - G3`)
- `KC_GOOGLE_PLAY_PACKAGE_NAME=dev.kingscove.app`

Set secrets via `fly secrets set -a kings-cove`:

- **Web Stripe (keep existing):** `KC_STRIPE_SECRET_KEY`, `KC_STRIPE_PRICE_ID`, `KC_STRIPE_WEBHOOK_SECRET`
- **Google Play Billing verification:** `KC_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON='<service-account-json>'` (Grant the service account *View financial data* + *Manage orders and subscriptions* in Google Play Console → API access)
- **App Store Server Notifications v2 (optional refund revocation):** point App Store Connect → App Information → App Store Server Notifications (Production & Sandbox URLs) to `https://kings-cove.fly.dev/webhooks/apple`
- **App Review Demo Login (recommended during Apple/Google review):**
  ```sh
  fly secrets set -a kings-cove KC_REVIEW_EMAIL=reviewer@kingscove.app KC_REVIEW_CODE=424242
  ```
  Pre-grant hosting to `reviewer@kingscove.app` via Profile → Founder Grant (or leave free if testing IAP), and include the email + 6-digit code in App Review notes.

## Building & Packaging

### 1. App Icons
Add a 1024×1024 square PNG icon (no transparency for iOS) at `app/assets/icon.png` and add `"icon": "assets/icon.png"` to `app/nsh.json` (or pass `--icon` to `nsh package`).

### 2. iOS (StoreKit 2 compiles automatically via `app/build.rs`)
```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd app
KC_SERVER_URL=https://kings-cove.fly.dev KC_WEB_URL=https://kingscove.app/ \
  nsh run --target ios          # simulator

KC_SERVER_URL=https://kings-cove.fly.dev KC_WEB_URL=https://kingscove.app/ \
  nsh package --target ios \
    --sign "Apple Distribution: YOUR NAME (TEAMID)" \
    --profile /path/to/KingsCove.mobileprovision
```

### 3. Android (Gradle + Google Play Billing wrapper in `mobile/android/`)
1. Install Android SDK/NDK and Rust target `rustup target add aarch64-linux-android armv7-linux-androideabi`.
2. Build `libnsh.so` with `KC_SERVER_URL=https://kings-cove.fly.dev KC_WEB_URL=https://kingscove.app/` and place the `.so` files into `mobile/android/app/src/main/jniLibs/<abi>/libnsh.so` and NSH's `nsh.aar` into `mobile/android/app/libs/nsh.aar`.
3. Build a signed App Bundle from `mobile/android/`:
   ```sh
   ./gradlew :app:bundleRelease
   ```
   Upload `mobile/android/app/build/outputs/bundle/release/app-release.aab` to Google Play Console.

## Universal Links, App Links & Legal Pages

Host these static files on `https://kingscove.app/`:
- `/.well-known/apple-app-site-association` (with your Apple Team ID + `dev.kingscove.app`)
- `/.well-known/assetlinks.json` (with your Play App Signing SHA-256 certificate fingerprint)
- `/privacy` (Privacy Policy linked from Settings → Privacy Policy and store listings)
