import java.io.FileInputStream
import java.util.Properties

plugins {
    id("com.android.application")
}

// Builds the Rust library for one Gradle variant. Debug builds stay fast;
// release builds use the optimized Cargo profile (LTO, stripped).
fun registerCargoBuild(name: String, release: Boolean) =
    tasks.register<Exec>(name) {
        workingDir = rootProject.projectDir
        environment("ANDROID_HOME", System.getenv("ANDROID_HOME") ?: "C:\\Android\\Sdk")
        environment(
            "ANDROID_NDK_HOME",
            System.getenv("ANDROID_NDK_HOME") ?: "C:\\Android\\Sdk\\ndk\\27.2.12479018"
        )
        commandLine(
            listOf(
                "cargo", "ndk",
                "-t", "arm64-v8a",
                "-o", "app/src/main/jniLibs",
                "build",
                "-p", "supbooster-android",
            ) + if (release) listOf("--release") else emptyList()
        )
    }

val cargoBuildDebug = registerCargoBuild("cargoBuildDebug", release = false)
val cargoBuildRelease = registerCargoBuild("cargoBuildRelease", release = true)

// Optional release signing. Keep keystore.properties and the .jks outside the
// repository; when they are absent the release build falls back to debug
// signing so a local build still works.
val keystorePropertiesFile = rootProject.file("keystore.properties")
val keystoreProperties = Properties()
val hasReleaseKeystore = keystorePropertiesFile.exists()
if (hasReleaseKeystore) {
    FileInputStream(keystorePropertiesFile).use { keystoreProperties.load(it) }
}

android {
    namespace = "com.supreaxd.supbooster"
    compileSdk = 34
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "com.supreaxd.supbooster"
        minSdk = 26
        targetSdk = 34
        versionCode = 10602
        versionName = "1.6.2"

        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    signingConfigs {
        if (hasReleaseKeystore) {
            create("release") {
                storeFile = rootProject.file(keystoreProperties.getProperty("storeFile"))
                storePassword = keystoreProperties.getProperty("storePassword")
                keyAlias = keystoreProperties.getProperty("keyAlias")
                keyPassword = keystoreProperties.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
        }
        release {
            isMinifyEnabled = false
            signingConfig = if (hasReleaseKeystore) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

tasks.configureEach {
    when (name) {
        "preDebugBuild" -> dependsOn(cargoBuildDebug)
        "preReleaseBuild" -> dependsOn(cargoBuildRelease)
    }
}


