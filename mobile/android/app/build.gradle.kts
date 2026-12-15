plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.kingscove.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.kingscove.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("com.android.billingclient:billing-ktx:7.1.1")
    // Place NSH's `nsh.aar` in `mobile/android/app/libs/nsh.aar` and compiled
    // `libnsh.so` binaries in `mobile/android/app/src/main/jniLibs/<abi>/libnsh.so`.
    implementation(fileTree(mapOf("dir" to "libs", "include" to listOf("*.aar", "*.jar"))))
}
