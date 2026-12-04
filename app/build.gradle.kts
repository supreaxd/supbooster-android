plugins {
    id("com.android.application")
}

val cargoProfile = (project.findProperty("cargoProfile") as String?) ?: "debug"
val cargoArgs = mutableListOf(
    "cargo", "ndk",
    "-t", "arm64-v8a",
    "-o", "app/src/main/jniLibs",
    "build",
    "-p", "supbooster-android",
)
if (cargoProfile == "release") {
    cargoArgs.add("--release")
}

val cargoBuild = tasks.register<Exec>("cargoBuild") {
    workingDir = rootProject.projectDir
    environment("ANDROID_HOME", System.getenv("ANDROID_HOME") ?: "C:\\Android\\Sdk")
    environment(
        "ANDROID_NDK_HOME",
        System.getenv("ANDROID_NDK_HOME") ?: "C:\\Android\\Sdk\\ndk\\27.2.12479018"
    )
    commandLine(cargoArgs)
}

android {
    namespace = "com.supreaxd.supbooster"
    compileSdk = 34
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "com.supreaxd.supbooster"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
        }
        release {
            isMinifyEnabled = false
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

tasks.named("preBuild").configure {
    dependsOn(cargoBuild)
}
