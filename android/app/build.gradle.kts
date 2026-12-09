// The routee phone app (docs/phone.md). The Rust core in ../phone-android is built by the
// tasks below: `cargo ndk` makes libroutee_phone.so for the APK, and UniFFI generates the Kotlin
// bindings from a host build of the same crate. Needs cargo, cargo-ndk, the aarch64-linux-android
// Rust target, the NDK (ANDROID_NDK_HOME) and CMake on PATH (for Opus).
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val rustDir = rootProject.projectDir.resolve("../phone-android").canonicalFile
val rustJniLibs = layout.buildDirectory.dir("rustJniLibs")
val uniffiOut = layout.buildDirectory.dir("generated/uniffi")
val hostLib = rustDir.resolve(
    "target/debug/" + when {
        System.getProperty("os.name").startsWith("Windows") -> "routee_phone.dll"
        System.getProperty("os.name").startsWith("Mac") -> "libroutee_phone.dylib"
        else -> "libroutee_phone.so"
    }
)

val cargoNdk by tasks.registering(Exec::class) {
    description = "Builds libroutee_phone.so for arm64-v8a with cargo-ndk."
    workingDir = rustDir
    inputs.dir(rustDir.resolve("src"))
    inputs.dir(rustDir.resolve("../phone-core/src"))
    inputs.file(rustDir.resolve("Cargo.toml"))
    outputs.dir(rustJniLibs)
    commandLine(
        "cargo", "ndk", "-t", "arm64-v8a", "-P", "28",
        "-o", rustJniLibs.get().asFile.absolutePath,
        "build", "--release", "--lib",
    )
}

val hostBuild by tasks.registering(Exec::class) {
    description = "Builds the crate for this machine, for the bindings generator to read."
    workingDir = rustDir
    inputs.dir(rustDir.resolve("src"))
    inputs.file(rustDir.resolve("Cargo.toml"))
    outputs.file(hostLib)
    commandLine("cargo", "build", "--quiet", "--lib")
}

val uniffiBindings by tasks.registering(Exec::class) {
    description = "Generates the Kotlin bindings from the host build of the same crate."
    dependsOn(hostBuild)
    workingDir = rustDir
    inputs.file(hostLib)
    outputs.dir(uniffiOut)
    commandLine(
        "cargo", "run", "--quiet", "--bin", "uniffi-bindgen", "--",
        "generate", "--no-format", "--library", hostLib.absolutePath,
        "--language", "kotlin", "--out-dir", uniffiOut.get().asFile.absolutePath,
    )
}

android {
    namespace = "routee.phone"
    compileSdk = 35

    // Release signing comes from the environment, never from the repo: CI fills these from
    // repository secrets. Without them a release build is left unsigned (and won't install).
    val keystore = System.getenv("ROUTEE_KEYSTORE")?.takeIf { it.isNotBlank() }?.let(::file)
    signingConfigs {
        if (keystore != null) {
            create("release") {
                storeFile = keystore
                storePassword = System.getenv("ROUTEE_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ROUTEE_KEY_ALIAS")
                keyPassword = System.getenv("ROUTEE_KEY_PASSWORD")
            }
        }
    }

    defaultConfig {
        applicationId = "routee.phone"
        // 28, not lower: UniFFI's bindings call Reference.reachabilityFence (API 28) on every
        // call into the Rust core.
        minSdk = 28
        targetSdk = 35
        // CI sets these from the release tag (v1.2.3 gives 1.2.3 and code 10203).
        versionName = System.getenv("ROUTEE_VERSION_NAME") ?: "0.1.0"
        versionCode = System.getenv("ROUTEE_VERSION_CODE")?.toInt() ?: 1
        ndk { abiFilters += "arm64-v8a" }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }

    buildFeatures { compose = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets["main"].java.srcDir(uniffiOut)
    sourceSets["main"].jniLibs.srcDir(rustJniLibs)

    lint {
        warningsAsErrors = false
        abortOnError = true
        // The generated bindings aren't ours to lint (lint.xml quiets the one check that still
        // reaches them).
        checkGeneratedSources = false
        lintConfig = file("lint.xml")
    }
}

kotlin {
    jvmToolchain(17)
}

// Every control is routee's own: nothing Material may come in, not even through a library.
val noMaterial by tasks.registering {
    doLast {
        val found = configurations.getByName("debugRuntimeClasspath").incoming.resolutionResult.allComponents
            .mapNotNull { it.moduleVersion }
            .filter { it.group.startsWith("androidx.compose.material") || it.group.startsWith("com.google.android.material") }
        check(found.isEmpty()) { "Material came in: " + found.joinToString { "${it.group}:${it.name}" } }
    }
}

tasks.named("preBuild") {
    dependsOn(cargoNdk, uniffiBindings, noMaterial)
}

dependencies {
    // UniFFI's Kotlin bindings call the library through JNA.
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation(platform("androidx.compose:compose-bom:2025.04.01"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.animation:animation")
    // Replies are markdown, from the renderer's core: no Material, and no image loading, so
    // nothing in a reply makes the phone fetch.
    implementation("com.mikepenz:multiplatform-markdown-renderer-android:0.33.0")
    testImplementation("junit:junit:4.13.2")
    // QR scanning without Google Play Services: CameraX for frames, ZXing to decode.
    implementation("androidx.camera:camera-camera2:1.4.1")
    implementation("androidx.camera:camera-lifecycle:1.4.1")
    implementation("androidx.camera:camera-view:1.4.1")
    implementation("com.google.zxing:core:3.5.3")
}
