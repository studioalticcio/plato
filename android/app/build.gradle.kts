plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.plato.boox"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.plato.boox"
        minSdk = 30       // Note Air 3 ships with Android 12 (API 31)
        targetSdk = 34
        versionCode = 1
        versionName = "0.9.45"

        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }

    // The native library is built by cargo-ndk, not by CMake/ndk-build.
    // It should be placed in app/src/main/jniLibs/arm64-v8a/libplato_boox.so
    sourceSets {
        getByName("main") {
            jniLibs.srcDirs("src/main/jniLibs")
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
    implementation("androidx.core:core-ktx:1.12.0")
}
