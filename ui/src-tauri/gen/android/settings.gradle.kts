pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "AudioBridge"
include(":app")

// Tauri's own Android library, from the cargo registry.
val tauriSettings = file("tauri.settings.gradle")
check(tauriSettings.isFile) { "run `npm run tauri android build -- --apk --target aarch64` in ui/ first" }
apply(from = tauriSettings)
