import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

// The Firebase project for pushes through FCM (docs/mobile.md, "Push"): `firebase.properties`
// next to this file (not in the repository) or GITOODO_FIREBASE_* in the environment. Without
// them the app builds and runs without push; the local watch notifies as before.
val firebaseProperties = Properties().apply {
    val propFile = file("firebase.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

fun firebase(name: String): String =
    (firebaseProperties.getProperty(name) ?: System.getenv("GITOODO_FIREBASE_" + name.uppercase()) ?: "")
        .replace("\\", "").replace("\"", "")

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// The upload key for Google Play (docs/mobile.md, "Release"): `keystore.properties` in
// src-mobile/gen/android (not in the repository; keys storeFile, storePassword, keyAlias,
// keyPassword) or GITOODO_ANDROID_KEYSTORE, _KEYSTORE_PASSWORD, _KEY_ALIAS, _KEY_PASSWORD in the
// environment. Without them the release AAB stays unsigned; signing is the release process's.
val keystoreProperties = Properties().apply {
    val propFile = rootProject.file("keystore.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

fun keystore(name: String, env: String): String? =
    keystoreProperties.getProperty(name) ?: System.getenv(env)?.takeIf { it.isNotEmpty() }

val uploadKeystore = keystore("storeFile", "GITOODO_ANDROID_KEYSTORE")
require(!rootProject.file("keystore.properties").exists() || !uploadKeystore.isNullOrBlank()) {
    "keystore.properties must specify storeFile for the release upload key"
}

android {
    compileSdk = 37
    if (uploadKeystore != null) {
        signingConfigs {
            create("release") {
                storeFile = rootProject.file(uploadKeystore)
                storePassword = keystore("storePassword", "GITOODO_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = keystore("keyAlias", "GITOODO_ANDROID_KEY_ALIAS")
                keyPassword = keystore("keyPassword", "GITOODO_ANDROID_KEY_PASSWORD")
            }
        }
    }
    namespace = "de.gitoodo.app.mobile"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "de.gitoodo.app.mobile"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
        buildConfigField("String", "FIREBASE_APP_ID", "\"${firebase("app_id")}\"")
        buildConfigField("String", "FIREBASE_API_KEY", "\"${firebase("api_key")}\"")
        buildConfigField("String", "FIREBASE_PROJECT_ID", "\"${firebase("project_id")}\"")
        buildConfigField("String", "FIREBASE_SENDER_ID", "\"${firebase("sender_id")}\"")
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (uploadKeystore != null) {
                signingConfig = signingConfigs.getByName("release")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    // Pushes (PushService.kt); initialised only with a Firebase project (firebase.properties).
    implementation("com.google.firebase:firebase-messaging:25.0.1")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
