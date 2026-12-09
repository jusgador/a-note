import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// Release signing key, kept outside the repository: created by scripts/criar-chave-android.ps1,
// found through ANOTE_KEYSTORE_PROPERTIES or in ~/.anote-assinatura. The password comes from that
// file or, when it is not stored there, from ANOTE_KEYSTORE_PASSWORD. Without the file the release
// APK is left unsigned, as before.
val signingProperties = Properties().apply {
    val path = System.getenv("ANOTE_KEYSTORE_PROPERTIES")
        ?: "${System.getProperty("user.home")}/.anote-assinatura/keystore.properties"
    val propFile = file(path)
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

android {
    compileSdk = 37
    namespace = "com.ricardo.anote"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.ricardo.anote"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    signingConfigs {
        val storePath = signingProperties.getProperty("storeFile")
        val password = signingProperties.getProperty("password")
            ?: System.getenv("ANOTE_KEYSTORE_PASSWORD")
        val buildingRelease = gradle.startParameter.taskNames.any { it.contains("Release") }
        if (storePath != null && password == null && buildingRelease) {
            throw GradleException(
                "Senha da chave de assinatura ausente: grave-a no keystore.properties " +
                    "ou defina ANOTE_KEYSTORE_PASSWORD."
            )
        }
        if (storePath != null && password != null) {
            create("release") {
                storeFile = file(storePath)
                storePassword = password
                keyAlias = signingProperties.getProperty("keyAlias", "anote")
                keyPassword = password
            }
        }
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
            signingConfigs.findByName("release")?.let { signingConfig = it }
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
    implementation("androidx.biometric:biometric:1.1.0")
    // FIDO2 security keys over NFC and USB: CTAP2 spoken directly to the key (Fido2Helper.kt)
    implementation("com.yubico.yubikit:android:3.3.0")
    implementation("com.yubico.yubikit:fido:3.3.0")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    // Pairing QR code reader (QrScanner.kt): CameraX for the camera, zxing-cpp (Apache-2.0) to
    // decode on the device. Chosen over ML Kit, which sends usage data to Google and needs
    // Google Play services. zxing-cpp 3.1 and later are built with a newer Kotlin than this
    // project's compiler (2.2) reads; 3.0.2 has the same API.
    implementation("androidx.camera:camera-camera2:1.5.2")
    implementation("androidx.camera:camera-lifecycle:1.5.2")
    implementation("androidx.camera:camera-view:1.5.2")
    implementation("io.github.zxing-cpp:android:3.0.2")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

// A test copy next to the installed app: with ANOTE_ANDROID_ID_SUFFIX (".teste", for example) the
// debug build gets another application id, so it installs beside the real one, with data of its
// own, and nothing of the installed app is touched. The Java package stays the same, so the
// classes called from Rust are found as usual. Done here, on the variant, because the Tauri CLI
// deletes at every build any line of this file that sets the suffix on the build type.
androidComponents {
    onVariants(selector().withBuildType("debug")) { variant ->
        val suffix = System.getenv("ANOTE_ANDROID_ID_SUFFIX")
        if (!suffix.isNullOrBlank()) {
            variant.applicationId.set("com.ricardo.anote$suffix")
        }
    }
}

apply(from = file("tauri.build.gradle.kts"))
