import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Release signing key: AUDIOBRIDGE_KEYSTORE_PROPS names a properties file with storeFile, storePassword,
// keyAlias and keyPassword. Without it the release APK is built unsigned; debug builds are unaffected.
val releaseKeystoreProps: Properties? = providers.environmentVariable("AUDIOBRIDGE_KEYSTORE_PROPS").orNull
    ?.takeIf { it.isNotBlank() }
    ?.let { path -> Properties().apply { file(path).inputStream().use { load(it) } } }

// The version comes from tauri.conf.json and tauri.android.conf.json; the Tauri CLI writes it here.
val tauriProperties = Properties().apply { file("tauri.properties").inputStream().use { load(it) } }

android {
    namespace = "app.audiobridge"
    compileSdk = 36
    // Strips the Rust libraries.
    ndkVersion = providers.gradleProperty("ndkVersion").getOrElse("30.0.16248370")

    defaultConfig {
        applicationId = "app.audiobridge"
        minSdk = 26
        targetSdk = 35
        versionCode = tauriProperties.getProperty("tauri.android.versionCode").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName")
        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    // The Tauri CLI builds and collects the "universal" flavor.
    flavorDimensions += "abi"
    productFlavors {
        create("universal") { dimension = "abi" }
    }

    signingConfigs {
        releaseKeystoreProps?.let { props ->
            create("release") {
                storeFile = file(props.getProperty("storeFile"))
                storePassword = props.getProperty("storePassword")
                keyAlias = props.getProperty("keyAlias")
                keyPassword = props.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        // The Tauri CLI looks for this block by name.
        getByName("debug") {}
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            proguardFiles("proguard-tauri.pro", "src/main/java/app/audiobridge/generated/proguard-wry.pro")
            signingConfig = signingConfigs.findByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // The Kotlin files that wry generates read BuildConfig.DEBUG.
    buildFeatures {
        buildConfig = true
    }

    testOptions {
        unitTests.isReturnDefaultValues = false
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.16.0")
    // Tauri's screen: the versions of its own project template. Tauri lists its two libraries in the generated
    // tauri.build.gradle.kts, but lint 9.3.1 crashes on an applied script; a new Tauri plugin must be added here.
    implementation(project(":tauri-android"))
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}

// Two native libraries: libaudiobridge.so belongs to the service and is loaded without a screen, libaudiobridge_ui.so
// is Tauri with the web screen inside. -PskipRust packages what the last build left (tests, lint).
val uiDir: File = rootProject.projectDir.resolve("../../..").canonicalFile
val repoRoot: File = uiDir.parentFile
val rustTargetDir: File = System.getenv("CARGO_TARGET_DIR")?.let { repoRoot.resolve(it) } ?: repoRoot.resolve("target")
val engineLibs: Provider<Directory> = layout.buildDirectory.dir("engineLibs")
val skipRust: Boolean = providers.gradleProperty("skipRust").isPresent

android.sourceSets.named("main") { jniLibs.srcDir(engineLibs.get().asFile) }

val buildEngineLib by tasks.registering(Exec::class) {
    group = "build"
    description = "Builds libaudiobridge.so (crates/android-native) for arm64-v8a with cargo-ndk."
    workingDir = repoRoot
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a",
        // AAudio (libaaudio.so) exists from API 26 (= minSdk); cargo-ndk defaults to API 21.
        "--platform", "26",
        "build", "--release",
        "-p", "audiobridge-android",
    )
    if (System.getenv("ANDROID_HOME").isNullOrEmpty() && System.getenv("ANDROID_NDK_HOME").isNullOrEmpty()) {
        environment("ANDROID_HOME", android.sdkDirectory.absolutePath)
    }
    // cargo tracks its own incremental state; always let it decide what to rebuild.
    outputs.upToDateWhen { false }
    onlyIf { !skipRust }
    // Not `cargo ndk -o`: cargo-ndk 4 copies every cdylib artifact, including iroh's own cdylibs.
    val builtLib = rustTargetDir.resolve("aarch64-linux-android/release/libaudiobridge.so")
    val packagedLib = engineLibs.map { it.file("arm64-v8a/${builtLib.name}").asFile }
    doLast { builtLib.copyTo(packagedLib.get(), overwrite = true) }
}

for (profile in listOf("Debug", "Release")) {
    // Works only under `tauri android build` or `tauri android dev`, which hand their options to this script.
    val buildScreenLib = tasks.register<Exec>("buildScreenLib$profile") {
        group = "build"
        description = "Links libaudiobridge_ui.so (ui/src-tauri) into src/main/jniLibs with the Tauri CLI."
        workingDir = uiDir
        commandLine("npm", "run", "--", "tauri", "android", "android-studio-script", "--target", "aarch64")
        if (profile == "Release") args("--release")
        outputs.upToDateWhen { false }
        onlyIf { !skipRust }
    }
    tasks.configureEach {
        if (name == "mergeUniversal${profile}JniLibFolders") dependsOn(buildEngineLib, buildScreenLib)
    }
}
