pluginManagement {
    // The Flutter SDK that builds ../app: `flutter.sdk` in local.properties, else FLUTTER_ROOT.
    val flutterSdk = java.util.Properties()
        .apply { file("local.properties").takeIf { it.isFile }?.inputStream()?.use { load(it) } }
        .getProperty("flutter.sdk") ?: System.getenv("FLUTTER_ROOT")
        ?: error("Flutter SDK not found: set flutter.sdk in android/local.properties or FLUTTER_ROOT")
    includeBuild("$flutterSdk/packages/flutter_tools/gradle")

    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    // The Flutter plugin also adds its repository to every project; only the ones listed here are used.
    repositoriesMode.set(RepositoriesMode.PREFER_SETTINGS)
    repositories {
        google()
        mavenCentral()
        maven("https://storage.googleapis.com/download.flutter.io")
    }
}

rootProject.name = "AudioBridge"
include(":app")
